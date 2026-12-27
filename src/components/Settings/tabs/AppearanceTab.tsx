import { useEffect, useRef, useState, type CSSProperties } from "react";
import { X, Check } from "lucide-react";
import { Disclosure } from "@/components/common/Disclosure";
import { useApp } from "@/store/app";
import type { BackgroundEffect, GlassStyle, ThemeColorKey, TitleBarMode } from "@/store/app";
import { MAX_CUSTOM_CSS, THEME_COLOR_KEYS } from "@/store/app";
import {
  BACKDROPS, BASE_PALETTE, CUSTOM_GRADIENT, MAC_NO_BLUR_MIN_OPACITY, minWindowOpacity, GLASS_STRENGTH_MAX, PANE_GAP_DEFAULT, PANE_GAP_MAX, PANE_RADIUS_DEFAULT,
  PANE_RADIUS_MAX, THEME_PRESETS, activePreset, backdropImage, paneAlpha,
  paneBlur, presetPalette, presetPrefs,
  type BackdropId, type ThemePreset, type WindowBlur,
} from "@/lib/themes";
import { STARTUP_ANIMATIONS, appOpacity, drawSplash, lengthOf, rgbOf, startupAnimation, type Played, type StartupAnimation } from "@/lib/splash";
import { GRID_LOOKS, LOOK_RADIUS, lookColours, lookOf, paletteOf, type GridLook } from "@/lib/gridTheme";
import { HexColorField } from "@/components/common/ColorPicker";
import { ToggleRow } from "@/components/common/Toggle";
import { formatCount } from "@/lib/format";
import { NumberField, OptionCards, SettingSelect, SliderRow } from "../controls";
import { MESSAGE_RANGE, UI_RANGE, sizesFor } from "@/lib/uiScale";
import { StreamingMarkdown } from "@/components/Renderers/StreamingMarkdown";
import { useThrottledStreaming } from "@/lib/useThrottledStreaming";
import { rovingKeyDown, rovingTab } from "@/lib/keyboard";
import { IS_MAC } from "@/lib/shortcuts";
import type { AppSettings } from "@/lib/types";

const ACCENT_PRESETS = ["#4f9cf9", "#22c55e", "#a855f7", "#f97316", "#ec4899", "#facc15"];

const FONT_PRESETS = ["Inter", "Roboto", "JetBrains Mono", "Fira Code", "Merriweather", "Lato"];

/** A face's name set in that face where this computer has it (installed, or already picked), else plain. Previews fetch nothing. */
const preview = (f: string): CSSProperties => ({ fontFamily: `"${f}", var(--font-family, "Inter", sans-serif)` });

const COLOR_LABELS: Record<ThemeColorKey, string> = {
  bg: "Background",
  panel: "Panels",
  panelHover: "Hover",
  border: "Borders",
  text: "Text",
  textMuted: "Muted text",
};

const BACKGROUND_EFFECTS: [BackgroundEffect, string][] = [
  ["none", "None"],
  ["particles", "Particles"],
  ["orbs", "Orbs"],
  ["aurora", "Aurora"],
  ["grid", "Grid"],
  ["stars", "Stars"],
  ["shooting", "Shooting stars"],
  ["waves", "Waves"],
  ["fireflies", "Fireflies"],
  ["boids", "Boids"],
  ["matrix", "Matrix rain"],
  ["topography", "Topography"],
  ["puzzle", "Puzzle"],
  ["mountains", "Mountains"],
  ["fish", "Fish"],
];

const GLASS_STYLES: [GlassStyle, string, string][] = [
  ["frosted", "Frosted", "Blurs what is behind the panes"],
  ["clear", "Clear", "No blur: the background stays sharp"],
  ["tinted", "Tinted", "Frosted, with a touch of your accent colour"],
];

const WINDOW_BLURS: [WindowBlur, string][] = [
  ["blur", "Blurred"],
  ["mica", "Tinted"],
  ["none", "Clear"],
];

const TITLE_BARS: [TitleBarMode, string][] = [
  ["shown", "Shown"],
  ["autohide", "Auto-hide"],
  ["hidden", "Hidden"],
];

const TITLE_BAR_HINTS: Record<TitleBarMode, string> = {
  shown: "Always there, above the panes.",
  autohide: "Appears when the pointer reaches the top edge.",
  hidden: "Point at the top edge for window buttons. Drag by the edge.",
};

/** Effects whose "Density" slider means something. */
const DENSITY_EFFECTS: BackgroundEffect[] = [
  "particles", "orbs", "stars", "shooting", "grid", "waves", "fireflies", "boids",
  "matrix", "topography", "puzzle", "mountains", "fish",
];

/**
 * Appearance (0.20): a theme to start from, what sits behind the panes, a few
 * switches, and the palette and custom CSS folded away under Advanced — the
 * first screen is for picking a look, not for building one.
 */
export function AppearanceTab() {
  const theme = useApp((s) => s.theme);
  const setTheme = useApp((s) => s.setTheme);
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [fontInput, setFontInput] = useState(appSettings.fontFamily ?? "");
  // Follow a change made elsewhere (the API, app_control): a stale copy here was
  // written back over it on the next blur.
  useEffect(() => setFontInput(appSettings.fontFamily ?? ""), [appSettings.fontFamily]);

  const auto = appSettings.uiSizeAuto;
  const uiPx = useApp((s) => s.uiPx); // an automatic size changes with the screen
  const { ui: uiFontSize, message: fontSize } = sizesFor(appSettings, uiPx / 16);
  const linked = !!appSettings.fontSizeLinked;

  function applyFont(f: string) {
    setFontInput(f);
    setAppSettings({ fontFamily: f });
  }

  const active = activePreset(theme);
  const glassStrength = theme.glassStrength ?? 0.5;
  const minOpacity = minWindowOpacity(theme);
  const windowOpacity = Math.max(theme.windowOpacity ?? 0.85, minOpacity);
  const paneGap = theme.paneGap ?? PANE_GAP_DEFAULT;
  const paneRadius = theme.paneRadius ?? PANE_RADIUS_DEFAULT;
  const nothingBehind = (theme.backdrop ?? "solid") === "solid" && theme.backgroundEffect === "none";

  return (
    <div className="flex flex-col gap-6">
      <section data-search="custom — pick one to start over">
        <div className="mb-2 flex items-baseline justify-between gap-3">
          <h3 className="text-sm font-medium">Theme</h3>
          {!active && (
            <span className="text-xs text-[var(--color-text-muted)]">Custom: pick one to start over</span>
          )}
        </div>
        {/* One Tab stop and the arrows between cards (0.21), but Enter or Space
            to pick: a theme replaces every colour, so passing over one must not. */}
        <div role="group" aria-label="Theme" onKeyDown={(e) => rovingKeyDown(e, "button[aria-pressed]")} className="grid grid-cols-3 narrow:grid-cols-2 gap-3">
          {THEME_PRESETS.map((p, i) => (
            <ThemeCard
              key={p.id}
              preset={p}
              active={active === p.id}
              tabIndex={rovingTab(active === p.id, i, !!active)}
              onPick={() => setTheme({ ...presetPrefs(p), followSystem: false })}
            />
          ))}
        </div>
      </section>

      <section>
        <h3 className="mb-2 text-sm font-medium">Your messages</h3>
        <OptionCards
          value={theme.messageStyle ?? "bubble"}
          onChange={(messageStyle) => setTheme({ messageStyle })}
          options={[
            ["bubble", "Bubble", "A bold bubble on the right"],
            ["editorial", "Editorial", "Large text; commands as keycaps"],
          ]}
        />
      </section>

      <section>
        <h3 className="mb-1 text-sm font-medium">Pictures from the web in answers</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Fetching a picture tells its site your address, and the picture's address can carry words from your chat to it. Pictures on your computer and in a chat's own files always show.
        </p>
        <OptionCards
          value={appSettings.webPictures}
          onChange={(webPictures) => setAppSettings({ webPictures })}
          options={[
            ["show", "Show", "Fetched as the answer appears"],
            ["ask", "Ask first", "A box with the site's name"],
            ["never", "Never", "Nothing is fetched"],
          ]}
        />
        {appSettings.webPictures === "ask" && appSettings.webPictureSites.length > 0 && (
          <div className="mt-3 flex flex-wrap items-center gap-2 text-xs">
            <span className="text-[var(--color-text-muted)]">Always shown:</span>
            {appSettings.webPictureSites.map((site) => (
              <button key={site} type="button" aria-label={`Stop always showing ${site}`} className="flex min-h-7 items-center gap-1 rounded border border-[var(--color-border)] px-2 hover:bg-[var(--color-panel-hover)]"
                onClick={() => setAppSettings((now) => ({ webPictureSites: now.webPictureSites.filter((s) => s !== site) }))}>
                {site}<X size={12} aria-hidden />
              </button>
            ))}
          </div>
        )}
      </section>

      <section>
        <h3 className="mb-1 text-sm font-medium">Cards on boards</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Goals, lists, automations and windows on a board. Chat cards stay as they are.</p>
        <OptionCards
          value={lookOf(theme.gridCards)}
          onChange={(gridCards) => setTheme({ gridCards })}
          options={GRID_LOOKS.map(([look, label, what]) => [look, label, what, <LookPicture key={look} look={look} />] as const)}
        />
      </section>

      <StartupSection />

      <section>
        <h3 className="mb-1 text-sm font-medium">Background</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Shows between the panes, and through them with glass on.
        </p>
        <BackdropPicker />
        <div className="mt-4 grid grid-cols-2 narrow:grid-cols-1 gap-4">
          <label className="block">
            <div className="mb-1 text-xs text-[var(--color-text-muted)]">Animation</div>
            <SettingSelect
              value={theme.backgroundEffect}
              onChange={(v) => setTheme({ backgroundEffect: v as BackgroundEffect })}
            >
              {BACKGROUND_EFFECTS.map(([val, label]) => (
                <option key={val} value={val}>{label}</option>
              ))}
            </SettingSelect>
          </label>
          {theme.backgroundEffect !== "none" && <EffectControls />}
        </div>
      </section>

      <section className="flex flex-col gap-4">
        <div>
          <h3 className="mb-2 text-sm font-medium">Light or dark</h3>
          <OptionCards
            value={theme.followSystem ? "system" : theme.mode}
            onChange={(v) => setTheme(v === "system" ? { followSystem: true } : { mode: v, followSystem: false })}
            options={[
              ["dark", "Dark"],
              ["light", "Light"],
              ["system", "Match system"],
            ]}
          />
        </div>

        <div className="flex flex-col gap-2">
          <ToggleRow
            label="Glass"
            description="Panes become frosted glass over the background"
            checked={!!theme.glassEnabled}
            onChange={(v) => setTheme({ glassEnabled: v })}
          />
          {theme.glassEnabled && (
            <div className="ml-3 flex flex-col gap-3 rounded border border-[var(--color-border)] p-3">
              {/* Shown as how much of the background comes through, which is
                  what the slider changes; the stored strength runs to 1.5. */}
              <SliderRow
                label="See-through"
                value={glassStrength}
                min={0.1} max={GLASS_STRENGTH_MAX} step={0.05}
                display={`${Math.round((1 - paneAlpha(theme)) * 100)}%`}
                onChange={(v) => setTheme({ glassStrength: v })}
              />
              <OptionCards
                value={theme.glassStyle ?? "frosted"}
                onChange={(glassStyle) => setTheme({ glassStyle })}
                options={GLASS_STYLES.map(([v, label]) => [v, label] as const)}
              />
              {theme.glassStyle !== "clear" && (
                <SliderRow
                  label="Blur behind panes"
                  value={theme.glassBlur ?? 1}
                  min={0} max={2} step={0.05}
                  display={paneBlur(theme) ? `${paneBlur(theme)}px` : "None"}
                  onChange={(v) => setTheme({ glassBlur: v })}
                />
              )}
              <p className="text-2xs text-[var(--color-text-muted)]">
                {nothingBehind
                  ? "Pick a background above to see glass."
                  : GLASS_STYLES.find(([v]) => v === (theme.glassStyle ?? "frosted"))?.[2]}
              </p>
            </div>
          )}

          <ToggleRow
            label="See-through window"
            description="Your desktop shows through. Text stays solid."
            checked={!!theme.windowTransparent}
            onChange={(v) => setTheme({ windowTransparent: v })}
          />
          {theme.windowTransparent && (
            <div className="ml-3 flex flex-col gap-3 rounded border border-[var(--color-border)] p-3">
              <SliderRow
                label="Opacity"
                value={windowOpacity}
                min={minOpacity} max={1} step={0.01}
                display={`${Math.round(windowOpacity * 100)}%`}
                onChange={(v) => setTheme({ windowOpacity: v })}
              />
              <div>
                <div className="mb-1.5 text-xs text-[var(--color-text-muted)]">What is behind the window</div>
                <OptionCards
                  value={theme.windowBlur ?? "blur"}
                  onChange={(windowBlur) => setTheme({ windowBlur })}
                  options={WINDOW_BLURS}
                />
              </div>
              <p className="text-2xs text-[var(--color-text-muted)]">
                {IS_MAC
                  ? `With Clear, opacity stays at ${Math.round(MAC_NO_BLUR_MIN_OPACITY * 100)}% or more so text stays readable.`
                  : "Tinted needs Windows 11 and shows your wallpaper's colour."}
              </p>
            </div>
          )}
        </div>

        <div>
          <h3 className="mb-2 text-sm font-medium">Title bar</h3>
          <OptionCards
            value={theme.titleBar ?? "shown"}
            onChange={(titleBar) => setTheme({ titleBar })}
            options={TITLE_BARS}
          />
          <p className="mt-2 text-2xs text-[var(--color-text-muted)]">
            {TITLE_BAR_HINTS[theme.titleBar ?? "shown"]}
          </p>
        </div>

        <div>
          <div className="mb-2 flex items-baseline justify-between gap-3">
            <h3 className="text-sm font-medium">Panes</h3>
            {(paneGap !== PANE_GAP_DEFAULT || paneRadius !== PANE_RADIUS_DEFAULT) && (
              <button
                onClick={() => setTheme({ paneGap: PANE_GAP_DEFAULT, paneRadius: PANE_RADIUS_DEFAULT })}
                className="text-xs text-[var(--color-text-muted)] hover:text-[var(--color-accent)]"
              >
                Reset
              </button>
            )}
          </div>
          <div className="grid grid-cols-2 narrow:grid-cols-1 gap-4">
            <SliderRow
              label="Gap between panes"
              value={paneGap}
              min={0} max={PANE_GAP_MAX} step={1}
              display={`${paneGap}px`}
              onChange={(v) => setTheme({ paneGap: v })}
            />
            <SliderRow
              label="Corner roundness"
              value={paneRadius}
              min={0} max={PANE_RADIUS_MAX} step={1}
              display={`${paneRadius}px`}
              onChange={(v) => setTheme({ paneRadius: v })}
            />
          </div>
          <div className="mt-3">
            <OptionCards
              value={appSettings.sideColumns}
              onChange={(sideColumns) => setAppSettings({ sideColumns })}
              options={[
                ["steady", "Side columns keep their width", "When the window changes size, chats and boards give or take the room."],
                ["share", "Side columns grow and shrink", "They take the same share of any window."],
              ]}
            />
          </div>
        </div>

        <div>
          <h3 className="mb-2 text-sm font-medium">Settings opens</h3>
          <OptionCards
            value={appSettings.settingsOpenIn === "tab" ? "tab" : "dialog"}
            onChange={(settingsOpenIn) => setAppSettings({ settingsOpenIn })}
            options={[
              ["dialog", "In a dialog"],
              ["tab", "As a tab"],
            ]}
          />
          <p className="mt-2 text-2xs text-[var(--color-text-muted)]">
            {appSettings.settingsOpenIn === "tab" ? "Opens as a tab; docks, splits and floats like any other." : "Opens over what you are doing; Escape closes it."}
          </p>
        </div>
      </section>

      {/* Everything past the everyday choices above: one fold, closed. */}
      <Advanced>
        <section>
          <h3 className="mb-2 text-sm font-medium">Accent colour</h3>
          <div className="flex flex-wrap items-center gap-2">
            {ACCENT_PRESETS.map((c) => (
              <button
                key={c}
                onClick={() => setTheme({ accent: c })}
                className={`h-7 w-7 rounded-full border-2 ${theme.accent.toLowerCase() === c.toLowerCase() ? "border-[var(--color-text)]" : "border-transparent"}`}
                style={{ background: c }}
                title={c}
              />
            ))}
            <div className="ml-2 flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
              Any colour
              <HexColorField
                value={theme.accent}
                onChange={(accent) => setTheme({ accent })}
                title="Custom accent colour"
              />
            </div>
          </div>
        </section>

        <ToggleRow
          label="Shadows"
          description="Soft shadows under menus, dialogs and floating panes"
          checked={!!theme.shadowsEnabled}
          onChange={(v) => setTheme({ shadowsEnabled: v })}
        />

        <label className="flex flex-col gap-1">
          <span className="text-sm font-medium">Chats in sidebar</span>
          <span className="text-xs text-[var(--color-text-muted)]">
            Recent shows this many chats and boards, then “Show more”. 0 shows all (slow on a long history).
          </span>
          <NumberField value={appSettings.sidebarChatLimit} min={0} max={1_000_000} onCommit={(v) => setAppSettings({ sidebarChatLimit: v })} />
        </label>

        <section>
          <h3 className="mb-1 text-sm font-medium">Home screen</h3>
          <p className="mb-2 text-xs text-[var(--color-text-muted)]">Under the box: what needs you, then your latest chats, boards, notebooks and goals.</p>
          <div className="flex flex-col gap-3">
            <ToggleRow label="Show your work" description="Off: just the box" checked={appSettings.homeWork !== false} onChange={(v) => setAppSettings({ homeWork: v })} />
            <ToggleRow label="Last line of each chat" description="Off: names only. Locked chats never show one" checked={appSettings.homeLastLines !== false} onChange={(v) => setAppSettings({ homeLastLines: v })} />
            <label className="flex flex-col gap-1">
              <span className="text-sm font-medium">Rows</span>
              <span className="text-xs text-[var(--color-text-muted)]">0 fits the pane: 3 to 8.</span>
              <NumberField value={appSettings.homeRows ?? 0} min={0} max={30} onCommit={(v) => setAppSettings({ homeRows: v })} />
            </label>
          </div>
        </section>

        <PaletteSection />

        <section data-search="typography">
          <h3 className="mb-1 text-sm font-medium">Font and text size</h3>
          <p className="mb-2 text-xs text-[var(--color-text-muted)]">For messages and for the rest of the app.</p>
          <div className="grid grid-cols-2 narrow:grid-cols-1 gap-4">
            <div>
              <div className="mb-1 text-xs text-[var(--color-text-muted)]">Font</div>
              <select
                value={FONT_PRESETS.includes(fontInput) ? fontInput : fontInput ? "__custom" : ""}
                onChange={(e) => {
                  const v = e.target.value;
                  if (v === "__custom") return;
                  applyFont(v);
                }}
                style={{ fontFamily: `"${fontInput || "Inter"}", var(--font-family)` }}
                className="w-full rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-xs outline-none focus:border-[var(--color-accent)]"
              >
                <option value="" style={{ fontFamily: "Inter, sans-serif" }}>Default (Inter)</option>
                {FONT_PRESETS.map((f) => (
                  <option key={f} value={f} style={preview(f)}>{f}</option>
                ))}
                {fontInput && !FONT_PRESETS.includes(fontInput) && (
                  <option value="__custom" style={preview(fontInput)}>{fontInput} (custom)</option>
                )}
              </select>
              <div className="mt-2 flex gap-2">
                <input
                  value={fontInput}
                  onChange={(e) => setFontInput(e.target.value)}
                  onBlur={() => setAppSettings({ fontFamily: fontInput })}
                  onKeyDown={(e) => { if (e.key === "Enter") setAppSettings({ fontFamily: fontInput }); }}
                  placeholder="Any Google Font, e.g. Source Code Pro"
                  className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2.5 py-1.5 text-xs outline-none focus:border-[var(--color-accent)]"
                />
                {fontInput && (
                  <button
                    onClick={() => applyFont("")}
                    className="shrink-0 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-10 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
                  >
                    Reset
                  </button>
                )}
              </div>
              <div className="mt-1 text-2xs text-[var(--color-text-muted)]">Inter comes with the app. Other fonts are downloaded from Google Fonts.</div>
            </div>
            <div className="flex flex-col gap-3">
              <OptionCards
                value={auto ? "screen" : "hand"}
                // By hand starts from what is on screen, so choosing it changes nothing by itself.
                onChange={(v) => setAppSettings(v === "screen" ? { uiSizeAuto: true } : { uiSizeAuto: false, uiFontSize, fontSize })}
                options={[
                  ["screen", "Size to suit the screen", auto ? `${Math.round((uiFontSize / 16) * 100)}% on this one. Bigger on a large screen.` : "Bigger on a large screen."],
                  ["hand", "Set the size", "The same on every screen."],
                ]}
              />
              {!auto && (
                <>
                  <SliderRow
                    label="Message text"
                    value={fontSize}
                    min={MESSAGE_RANGE[0]} max={MESSAGE_RANGE[1]} step={1}
                    display={`${fontSize}px`}
                    onChange={(v) => setAppSettings({ fontSize: v })}
                  />
                  <div className={linked ? "pointer-events-none opacity-50" : ""}>
                    <SliderRow
                      label="Interface"
                      value={uiFontSize}
                      min={UI_RANGE[0]} max={UI_RANGE[1]} step={1}
                      display={`${uiFontSize}px`}
                      onChange={(v) => setAppSettings({ uiFontSize: v })}
                    />
                  </div>
                  <label className="flex cursor-pointer items-center gap-2 text-xs text-[var(--color-text-muted)]">
                    <input
                      type="checkbox"
                      checked={linked}
                      onChange={(e) => setAppSettings({ fontSizeLinked: e.target.checked })}
                    />
                    Scale the interface with message text
                  </label>
                </>
              )}
            </div>
          </div>
        </section>

        <StreamingSection />

        <section>
          <h3 className="mb-3 text-sm font-medium">Side by side layout</h3>
          <OptionCards
            value={appSettings.zoneLayout}
            onChange={(zoneLayout) => setAppSettings({ zoneLayout })}
            options={[
              ["chronological", "Chronological", "One column, in the order the replies arrived."],
              ["stacked", "Stacked", "One column, the chat's own zone first."],
              ["columns", "Columns", "A column for each answer, as Side by side chats always have."],
            ]}
          />
        </section>

        <section data-search="zone library page size">
          <h3 className="mb-2 text-sm font-medium">Zones on a library page</h3>
          <OptionCards
            align="center"
            value={appSettings.zoneLibraryPageSize || 6}
            onChange={(zoneLibraryPageSize) => setAppSettings({ zoneLibraryPageSize })}
            options={[[6, "6"], [9, "9"], [12, "12"], [15, "15"], [30, "30"]]}
          />
        </section>

        {/* Exporting a chat is a question of how the document looks — how much of
            the run it draws and in which theme — so it lives here with the rest of
            the appearance settings rather than under Chat. */}
        <section data-search="session log|append the session log|reasoning block|every turn and tool">
          <h3 className="mb-3 text-sm font-medium">Chat export</h3>
          <OptionCards
            layout="column"
            value={appSettings.pdfExportDetail}
            onChange={(pdfExportDetail) => setAppSettings({ pdfExportDetail })}
            options={[
              ["steps", "Every step",  "A card for each tool used and each bit of thinking."],
              ["rails", "Condensed",   "Steps in a row share one line. Plans, diagrams and files stay."],
              ["text",  "Text only",   "The conversation and its attachments, nothing else."],
            ]}
          />
          <p className="mb-2 mt-3 text-xs text-[var(--color-text-muted)]">
            Colours of the exported page.
          </p>
          <OptionCards
            value={appSettings.pdfExportTheme}
            onChange={(pdfExportTheme) => setAppSettings({ pdfExportTheme })}
            options={[
              ["app",   "Follow app"],
              ["light", "Light"],
              ["dark",  "Dark"],
            ]}
          />
          <p className="mt-3 text-xs text-[var(--color-text-muted)]">For one page: Margins “None”, Background graphics on.</p>

          <div className="mt-4 flex flex-col gap-3">
            <ToggleRow
              label="Include sub-agents"
              description="Nested under their answers."
              checked={appSettings.exportSubchats}
              onChange={(exportSubchats) => setAppSettings({ exportSubchats })}
            />
            <ToggleRow
              label="Add the full log at the end"
              description="Everything that happened, with times. PDF only."
              checked={appSettings.pdfExportSessionLog}
              onChange={(pdfExportSessionLog) => setAppSettings({ pdfExportSessionLog })}
            />
          </div>
        </section>

        <CustomCssSection />
      </Advanced>
    </div>
  );
}

/** A board card in look `look`, small, in the colours of the theme in force. */
function LookPicture({ look }: { look: GridLook }) {
  const p = paletteOf(useApp((s) => s.theme)), c = lookColours(look, p), filled = look === "colour", ink = filled ? c.onSolid : c.text;
  const faint = `color-mix(in srgb, ${ink} ${filled ? 40 : 20}%, transparent)`, rule = `1px solid ${look === "ledger" ? faint : p.border}`;
  const line = look === "chat" || look === "ledger", now = filled ? c.onSolid : p.accent;
  return (
    <div aria-hidden className="relative h-[4.75rem] w-full overflow-hidden rounded-md p-2" style={{ background: `color-mix(in srgb, ${p.text} 6%, ${p.bg})` }}>
      <div className="flex h-full flex-col overflow-hidden" style={{ background: filled ? c.solid : c.card, borderRadius: LOOK_RADIUS[look] / 2, border: line ? rule : undefined }}>
        <div className="flex h-3.5 shrink-0 items-center px-1.5" style={{ borderBottom: line ? rule : undefined, background: look === "chat" ? p.panel : undefined }}>
          <span className="h-[0.1875rem] w-1/2 rounded-full" style={{ background: ink, opacity: look === "glance" ? 0.5 : 0.9 }} />
        </div>
        <span className={`shrink-0 px-1.5 font-semibold leading-tight tabular-nums ${look === "glance" ? "text-xl" : "text-xs"}`} style={{ color: ink }}>$2.18</span>
        {look === "ledger"
          ? <div className="mt-auto flex flex-col">{[90, 60].map((w, i) => <span key={w} className="flex h-[0.5625rem] items-center px-1.5" style={{ borderTop: rule }}><i className="h-[0.1875rem]" style={{ width: `${w}%`, background: i ? faint : now }} /></span>)}</div>
          : look === "glance"
            ? <svg viewBox="0 0 60 14" preserveAspectRatio="none" className="mt-auto h-3.5 w-full"><path d="M0 11 15 8 30 10 45 5 60 2V14H0Z" fill={now} opacity={0.25} /><path d="M0 11 15 8 30 10 45 5 60 2" fill="none" stroke={now} strokeWidth={1.5} vectorEffect="non-scaling-stroke" /></svg>
            : <div className="mt-auto flex h-[1.125rem] items-end gap-[0.1875rem] px-1.5 pb-1">{[35, 60, 45, 75, 100].map((h) => <i key={h} className="flex-1 rounded-t-[2px]" style={{ height: `${h}%`, background: h === 100 ? now : faint }} />)}</div>}
      </div>
    </div>
  );
}

/** What plays while the app opens. Each card shows a moment of its own; picking one plays it. */
function StartupSection() {
  const theme = useApp((s) => s.theme), setTheme = useApp((s) => s.setTheme);
  const [last, play] = useState<{ name: StartupAnimation; n: number }>({ name: "none", n: 0 });
  return (
    <section>
      <h3 className="mb-1 text-sm font-medium">Start-up animation</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">Plays each time you open MultiZone, while it loads. A click or a key skips it.</p>
      <OptionCards
        value={startupAnimation(theme.startupAnimation)}
        onChange={(name) => { void setTheme({ startupAnimation: name }); play((l) => ({ name, n: l.n + 1 })); }}
        options={STARTUP_ANIMATIONS.map(([name, label, what]) => [name, label, what, <StartupPicture key={name} name={name} play={last.name === name ? last.n : 0} />] as const)}
      />
    </section>
  );
}

/** Where each animation rests in its card: far enough in to be told from the others. */
const REST: Record<Played, number> = { still: 0.3, swarm: 0.36, meet: 0.26, unfold: 0.38, tiles: 0.34 };

/** A start in small, over a little picture of the app: the real animation (lib/splash.ts) each time `play` goes up. */
function StartupPicture({ name, play }: { name: StartupAnimation; play: number }) {
  const p = paletteOf(useApp((s) => s.theme)), light = useApp((s) => s.theme.mode === "light");
  const canvas = useRef<HTMLCanvasElement>(null), app = useRef<HTMLDivElement>(null);
  const played = useRef(0);
  useEffect(() => {
    const cv = canvas.current, c = cv?.getContext("2d");
    if (!cv || !c || name === "none") return;
    const calm = window.matchMedia("(prefers-reduced-motion: reduce)").matches, shows = calm ? "still" : name;
    const W = cv.clientWidth, H = cv.clientHeight, dpr = window.devicePixelRatio || 1;
    cv.width = Math.round(W * dpr); cv.height = Math.round(H * dpr);
    const col = { accent: rgbOf(c, p.accent, "#4f9cf9"), bg: rgbOf(c, p.bg, "#0b0d10"), light };
    // Drawn as if in a window three times the card's size, which has the mark a little bigger than a real one.
    const frame = (as: Played, t: number) => {
      c.setTransform(dpr / 3, 0, 0, dpr / 3, 0, 0); c.clearRect(0, 0, W * 3, H * 3);
      drawSplash(c, as, t, W * 3, H * 3, col, calm);
      app.current!.style.opacity = String(appOpacity(as, t));
    };
    let raf = 0, start = 0;
    const rest = () => frame(name, REST[name]);
    const step = (now: number) => {
      start ||= now;
      const t = (now - start) / 1000;
      // The app stays up for a moment at the end, then the card is as it was.
      if (t > lengthOf(shows) + 0.5) return rest();
      frame(shows, Math.min(t, lengthOf(shows)));
      raf = requestAnimationFrame(step);
    };
    if (play !== played.current && play) raf = requestAnimationFrame(step);
    else rest();
    played.current = play;
    return () => cancelAnimationFrame(raf);
  }, [name, play, p.accent, p.bg, light]);
  const line = (w: string) => <i className="h-[0.1875rem] rounded-full" style={{ width: w, background: p.textMuted, opacity: 0.6 }} />;
  return (
    <div aria-hidden className="relative h-[4.75rem] w-full overflow-hidden rounded-md" style={{ background: p.bg }}>
      <div ref={app} className="absolute inset-[0.3125rem] flex gap-[0.25rem]">
        <div className="flex w-[30%] flex-col gap-[0.3125rem] rounded-[0.25rem] p-[0.375rem]" style={{ background: p.panel, boxShadow: `0 0 0 1px ${p.border}` }}>{line("80%")}{line("60%")}{line("70%")}</div>
        <div className="flex flex-1 flex-col gap-[0.3125rem] rounded-[0.25rem] p-[0.375rem]" style={{ background: p.bg, boxShadow: `0 0 0 1px ${p.border}` }}>{line("85%")}{line("65%")}{line("40%")}</div>
      </div>
      {name !== "none" && <canvas ref={canvas} className="absolute inset-0 h-full w-full" />}
    </div>
  );
}

/**
 * A built-in theme as a little window in its own colours: the backdrop, a
 * sidebar and a chat pane, glass where the theme has it.
 */
function ThemeCard({ preset, active, onPick, tabIndex }: { preset: ThemePreset; active: boolean; onPick: () => void; tabIndex: number }) {
  const c = presetPalette(preset);
  const prefs = presetPrefs(preset);
  const pane = (col: string) => (prefs.glassEnabled ? `color-mix(in srgb, ${col} 60%, transparent)` : col);
  const paneStyle = (col: string): CSSProperties => ({
    background: pane(col),
    boxShadow: `0 0 0 1px ${prefs.glassEnabled ? `color-mix(in srgb, ${c.text} 14%, transparent)` : c.border}`,
    backdropFilter: prefs.glassEnabled ? "blur(6px) saturate(1.5)" : undefined,
  });
  const line = (w: string, col: string) => <div className="h-[0.1875rem] rounded-full" style={{ width: w, background: col }} />;
  return (
    <button
      onClick={onPick}
      aria-pressed={active}
      tabIndex={tabIndex}
      className={`flex flex-col gap-1.5 rounded-lg p-1.5 text-left transition-shadow ${
        active ? "ring-2 ring-[var(--color-accent)]" : "ring-1 ring-[var(--color-border)] hover:ring-[var(--color-text-muted)]"
      }`}
    >
      <div
        className="relative h-[4.75rem] w-full overflow-hidden rounded-md"
        style={{
          backgroundColor: c.bg,
          backgroundImage: backdropImage(prefs),
          "--color-accent": c.accent,
          "--mz-glow": prefs.mode === "light" ? "55%" : "60%",
        } as CSSProperties}
      >
        <div className="absolute inset-x-[5px] bottom-[0.3125rem] top-[0.8125rem] flex gap-[0.25rem]">
          <div className="flex w-[30%] flex-col gap-[0.3125rem] rounded-[0.25rem] p-[0.375rem]" style={paneStyle(c.panel)}>
            {line("80%", c.textMuted)}
            {line("60%", c.textMuted)}
            {line("70%", c.textMuted)}
          </div>
          <div className="relative flex flex-1 flex-col gap-[0.3125rem] rounded-[0.25rem] p-[0.375rem]" style={paneStyle(c.bg)}>
            {line("85%", c.text)}
            {line("65%", c.text)}
            {line("40%", c.textMuted)}
            <div className="absolute bottom-[0.3125rem] right-[0.375rem] h-[0.4375rem] w-[1rem] rounded-full" style={{ background: c.accent }} />
          </div>
        </div>
      </div>
      <span className="flex items-center justify-between gap-1 px-0.5 text-xs">
        <span className="truncate">{preset.name}</span>
        {active && <Check size={12} className="shrink-0 text-[var(--color-accent)]" />}
      </span>
    </button>
  );
}

/** The backdrop: plain, a built-in gradient, or two colours of your own. */
function BackdropPicker() {
  const theme = useApp((s) => s.theme);
  const setTheme = useApp((s) => s.setTheme);
  const current = theme.backdrop ?? "solid";
  const from = theme.backdropFrom || CUSTOM_GRADIENT.from;
  const to = theme.backdropTo || CUSTOM_GRADIENT.to;
  const angle = theme.backdropAngle ?? CUSTOM_GRADIENT.angle;
  const pick = (backdrop: BackdropId) =>
    setTheme(backdrop === "custom" ? { backdrop, backdropFrom: from, backdropTo: to, backdropAngle: angle } : { backdrop });

  return (
    <div className="flex flex-col gap-3">
      <div role="radiogroup" aria-label="Backdrop" onKeyDown={(e) => rovingKeyDown(e, "[role=radio]", { select: true })} className="grid grid-cols-4 narrow:grid-cols-2 gap-2">
        {BACKDROPS.map((b, i) => (
          <button
            key={b.id}
            onClick={() => pick(b.id)}
            role="radio"
            aria-checked={current === b.id}
            tabIndex={rovingTab(current === b.id, i, BACKDROPS.some((x) => x.id === current))}
            className={`flex flex-col gap-1 rounded-md p-1 text-left text-2xs ${
              current === b.id ? "ring-2 ring-[var(--color-accent)]" : "ring-1 ring-[var(--color-border)] hover:ring-[var(--color-text-muted)]"
            }`}
          >
            <div
              className="h-9 w-full rounded"
              style={{
                backgroundColor: "var(--color-bg)",
                backgroundImage: backdropImage({ backdrop: b.id, backdropFrom: from, backdropTo: to, backdropAngle: angle }),
              }}
            />
            <span className="truncate px-0.5">{b.label}</span>
          </button>
        ))}
      </div>
      {current === "custom" && (
        <div className="flex flex-wrap items-center gap-x-5 gap-y-3">
          <div className="flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
            From
            <HexColorField value={from} onChange={(backdropFrom) => setTheme({ backdropFrom })} title="Gradient start" />
          </div>
          <div className="flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
            To
            <HexColorField value={to} onChange={(backdropTo) => setTheme({ backdropTo })} title="Gradient end" />
          </div>
          <div className="min-w-[12.5rem] flex-1">
            <SliderRow
              label="Direction"
              value={angle}
              min={0} max={360} step={15}
              display={`${angle}°`}
              onChange={(backdropAngle) => setTheme({ backdropAngle })}
            />
          </div>
        </div>
      )}
      {current !== "solid" && (
        <ToggleRow
          label="Slowly drift"
          description="The gradient moves, very gently"
          checked={!!theme.backdropMotion}
          onChange={(backdropMotion) => setTheme({ backdropMotion })}
        />
      )}
    </div>
  );
}

/** The tuning for the animated layer, once one is chosen. */
function EffectControls() {
  const theme = useApp((s) => s.theme);
  const setTheme = useApp((s) => s.setTheme);
  const grid = theme.backgroundEffect === "grid";
  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
        Colour
        <button
          onClick={() => setTheme({ effectColor: "accent" })}
          className={`rounded border px-2.5 py-1 text-xs ${
            theme.effectColor === "accent"
              ? "border-[var(--color-accent)] bg-[var(--color-panel-hover)] text-[var(--color-text)]"
              : "border-[var(--color-border)] hover:border-[var(--color-accent)]"
          }`}
        >
          Accent
        </button>
        <HexColorField
          // Following the accent is a mode, not a colour, so the field sits
          // empty there rather than showing an accent value that isn't stored.
          value={theme.effectColor === "accent" ? null : (theme.effectColor || null)}
          fallback={theme.accent}
          onChange={(effectColor) => setTheme({ effectColor })}
          title="Custom effect colour"
        />
      </div>
      <SliderRow
        label="Speed"
        value={theme.effectSpeed}
        min={0.1} max={3} step={0.1}
        display={`${theme.effectSpeed.toFixed(1)}×`}
        onChange={(v) => setTheme({ effectSpeed: v })}
      />
      {DENSITY_EFFECTS.includes(theme.backgroundEffect) && (
        <SliderRow
          label={grid ? "Scale" : "Amount"}
          value={theme.effectDensity}
          min={grid ? 15 : 10}
          max={grid ? 150 : 200}
          step={5}
          display={grid ? `${theme.effectDensity}px` : String(theme.effectDensity)}
          onChange={(v) => setTheme({ effectDensity: v })}
        />
      )}
      <SliderRow
        label="Strength"
        value={theme.effectOpacity}
        min={0.05} max={1} step={0.05}
        display={`${Math.round(theme.effectOpacity * 100)}%`}
        onChange={(v) => setTheme({ effectOpacity: v })}
      />
      <SliderRow
        label="Colour variety"
        value={theme.effectHue ?? 0}
        min={0} max={180} step={5}
        display={(theme.effectHue ?? 0) === 0 ? "Off" : `±${theme.effectHue}°`}
        onChange={(v) => setTheme({ effectHue: v })}
      />
    </div>
  );
}

/**
 * Everything past the everyday choices — the accent, every colour, fonts,
 * streaming, layout, export, custom CSS — folded away until asked for, so the
 * tab opens on picking a look rather than on building one.
 */
function Advanced({ children }: { children: React.ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <section>
      <button
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className="flex items-center gap-1 text-sm font-medium hover:text-[var(--color-accent)]"
      >
        <Disclosure open={open} size={14} />
        Advanced
        <span className="ml-1 text-xs font-normal text-[var(--color-text-muted)]">
          Accent, every colour, fonts, text streaming, layout, export, custom CSS
        </span>
      </button>
      {open && <div className="mt-4 flex flex-col gap-6">{children}</div>}
    </section>
  );
}

/** The palette, colour by colour, for the mode on screen. */
function PaletteSection() {
  const theme = useApp((s) => s.theme);
  const setTheme = useApp((s) => s.setTheme);

  // Colour editing always targets the mode currently on screen, so what you
  // change is what you see.
  const paletteKey = theme.mode === "light" ? "colorsLight" : "colorsDark";
  const overrides = (theme.mode === "light" ? theme.colorsLight : theme.colorsDark) ?? {};
  const base = BASE_PALETTE[theme.mode === "light" ? "light" : "dark"];

  function setColor(key: ThemeColorKey, value: string | null) {
    void setTheme((now) => {
      const next = { ...now[paletteKey] };
      if (value) next[key] = value;
      else delete next[key];
      return { [paletteKey]: next };
    });
  }

  return (
    <section>
      <h3 className="mb-2 text-sm font-medium">
        Colours · {theme.mode === "light" ? "Light" : "Dark"} mode
      </h3>
      {/* Two columns rather than three: each cell carries an editable hex
          alongside its swatch, and a colour you can read is worth more
          than a grid one row shorter. */}
      <div className="grid grid-cols-2 narrow:grid-cols-1 gap-x-8">
        {(Object.keys(THEME_COLOR_KEYS) as ThemeColorKey[]).map((key) => {
          const value = overrides[key] ?? base[key];
          const custom = !!overrides[key];
          return (
            <div key={key} className="flex items-center gap-2 py-1">
              <span className="min-w-0 flex-1 truncate text-xs">{COLOR_LABELS[key]}</span>
              <HexColorField
                value={value}
                onChange={(hex) => setColor(key, hex)}
                title={`${COLOR_LABELS[key]} — ${custom ? "custom" : "default"}`}
              />
              <button
                onClick={() => setColor(key, null)}
                title="Reset to default"
                disabled={!custom}
                className="shrink-0 text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:invisible"
              >
                <X size={11} />
              </button>
            </div>
          );
        })}
      </div>
      {Object.keys(overrides).length > 0 && (
        <div className="mt-1.5 flex justify-end">
          <button
            onClick={() => setTheme({ [paletteKey]: {} })}
            className="text-2xs text-[var(--color-text-muted)] underline hover:text-[var(--color-accent)]"
          >
            Reset all
          </button>
        </div>
      )}
    </section>
  );
}

/**
 * Custom CSS (0.11.3) — the escape hatch under the appearance settings.
 *
 * Everything above it is a control we chose to build; this is for the change we
 * didn't. It edits into local state and commits on a short idle, because the
 * theme row is written to the database on every commit and a write per keystroke
 * would be both wasteful and, through the settings-updated echo, jumpy.
 *
 * The variable list is not decoration: a stylesheet that hardcodes `#14171c`
 * breaks the moment the user switches to light mode, and `var(--color-panel)`
 * doesn't. Showing the names is the difference between an escape hatch and a
 * support question.
 */
function CustomCssSection() {
  const theme = useApp((s) => s.theme);
  const setTheme = useApp((s) => s.setTheme);
  const [draft, setDraft] = useState(theme.customCss ?? "");
  const [expanded, setExpanded] = useState(!!theme.customCss);
  const enabled = !!theme.customCssEnabled;

  // Follow the stored value when it changes underneath us — a model editing the
  // sheet over `app_control` is the case this exists for — but never while the
  // user is mid-edit, which is what the pending-commit ref rules out.
  const pending = useRef(false);
  const stored = theme.customCss ?? "";
  useEffect(() => {
    if (!pending.current) setDraft(stored);
  }, [stored]);

  const save = useRef(() => {});
  save.current = () => {
    pending.current = false;
    void setTheme({ customCss: draft.slice(0, MAX_CUSTOM_CSS) });
  };
  useEffect(() => {
    pending.current = draft !== stored;
    if (!pending.current) return;
    const id = setTimeout(() => save.current(), 400);
    return () => clearTimeout(id);
  }, [draft, stored]);
  // Leaving within that beat dropped the last words.
  useEffect(() => () => { if (pending.current) save.current(); }, []);

  const tooLong = draft.length > MAX_CUSTOM_CSS;

  return (
    <section>
      <button
        onClick={() => setExpanded((v) => !v)}
        className="mb-2 flex items-center gap-1 text-sm font-medium hover:text-[var(--color-accent)]"
      >
        <Disclosure open={expanded} size={14} />
        Custom CSS
      </button>
      {expanded && (
        <div className="flex flex-col gap-2">
          <ToggleRow
            label="Apply custom CSS"
            description="Off brings back the standard look."
            checked={enabled}
            onChange={(customCssEnabled) => setTheme({ customCssEnabled })}
          />
          <textarea
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            spellCheck={false}
            rows={10}
            placeholder={`/* e.g. */\n.sidebar { width: 220px; }\nbutton { border-radius: 2px; }`}
            className={`w-full resize-y rounded border bg-[var(--color-bg)] px-2.5 py-2 font-mono text-xs outline-none focus:border-[var(--color-accent)] ${
              tooLong ? "border-red-500/60" : "border-[var(--color-border)]"
            } ${enabled ? "" : "opacity-60"}`}
          />
          <div className="flex items-center justify-between gap-3 text-2xs text-[var(--color-text-muted)]">
            <span>
              To work in light and dark, use the theme's own colours:{" "}
              <code className="font-mono">
                {Object.values(THEME_COLOR_KEYS).join(", ")}, --color-accent
              </code>
            </span>
            <span className={`shrink-0 tabular-nums ${tooLong ? "text-red-500" : ""}`}>
              {formatCount(draft.length)}/{formatCount(MAX_CUSTOM_CSS)}
            </span>
          </div>
          {tooLong && (
            <p className="text-2xs text-red-500">
              Only the first {formatCount(MAX_CUSTOM_CSS)} characters are applied.
            </p>
          )}
          {!enabled && draft.trim() !== "" && (
            <p className="text-2xs text-[var(--color-text-muted)]">
              Saved, but not in use. Turn on “Apply custom CSS” to see it.
            </p>
          )}
        </div>
      )}
    </section>
  );
}

// ─── Chat ─────────────────────────────────────────────────────────────────────

// ─── Streaming text (0.18.3) ──────────────────────────────────────────────────

const SAMPLE =
  "Models rarely write at an even pace. Words arrive in bursts: half a sentence at once, then a pause " +
  "while the next one is decided. **Smoothing** spreads those bursts out, and the animation decides how " +
  "each new piece lands. Adjust the settings and replay to see the difference.";

/** How streamed answers arrive: pacing, unit, and the animation each piece gets. */
function StreamingSection() {
  const settings = useApp((s) => s.appSettings);
  const set = useApp((s) => s.setAppSettings);
  const animation = settings.streamAnimation ?? "fade";
  const smoothing = settings.streamSmoothingMs ?? 0;
  const ms = settings.streamAnimationMs ?? 250;

  return (
    <section data-search="streaming text|smoothing|reveal by|words when it is fast">
      <h3 className="mb-1 text-sm font-medium">Answers as they appear</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">How an answer appears while the model writes it.</p>
      <div className="grid grid-cols-2 narrow:grid-cols-1 gap-4">
        <label className="block">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">Animation</div>
          <SettingSelect
            value={animation}
            onChange={(v) => set({ streamAnimation: v as AppSettings["streamAnimation"] })}
          >
            <option value="none">None</option>
            <option value="fade">Fade in</option>
            <option value="rise">Rise</option>
            <option value="blur">Blur in</option>
            <option value="grow">Grow</option>
          </SettingSelect>
        </label>
        <label className="block">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">Show it by</div>
          <SettingSelect
            value={settings.streamUnit ?? "adaptive"}
            onChange={(v) => set({ streamUnit: v as AppSettings["streamUnit"] })}
          >
            <option value="char">Character</option>
            <option value="word">Whole word</option>
            <option value="adaptive">Automatic: words when it is fast</option>
          </SettingSelect>
        </label>
        <SliderRow
          label="Smoothing"
          value={smoothing}
          min={0} max={1000} step={50}
          display={smoothing === 0 ? "Off" : `${smoothing} ms`}
          onChange={(v) => set({ streamSmoothingMs: v })}
        />
        <SliderRow
          label="Animation length"
          value={ms}
          min={50} max={1000} step={25}
          display={animation === "none" ? "—" : `${ms} ms`}
          onChange={(v) => set({ streamAnimationMs: v })}
        />
      </div>
      <StreamPreview />
    </section>
  );
}

/**
 * The settings above, applied to a sample streamed the way a model streams:
 * uneven bursts with pauses between them.
 */
function StreamPreview() {
  const [text, setText] = useState("");
  const [streaming, setStreaming] = useState(false);
  const [run, setRun] = useState(0);

  useEffect(() => {
    let i = 0;
    let t: number;
    setText("");
    setStreaming(true);
    const next = () => {
      // Bursts of 1–24 characters, 20–220 ms apart: the jitter smoothing is for.
      i = Math.min(SAMPLE.length, i + 1 + Math.floor(Math.random() * 24));
      setText(SAMPLE.slice(0, i));
      if (i < SAMPLE.length) t = window.setTimeout(next, 20 + Math.random() * 200);
      else setStreaming(false);
    };
    t = window.setTimeout(next, 300);
    return () => window.clearTimeout(t);
  }, [run]);

  const visible = useThrottledStreaming(text, streaming);
  const live = streaming || visible !== text;
  const settings = useApp((s) => s.appSettings);
  const animation = settings.streamAnimation ?? "none";
  const ms = settings.streamAnimationMs ?? 250;

  return (
    <div className="mt-3">
      <div className="min-h-[5.5rem] rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-3 py-2">
        <StreamingMarkdown
          source={visible}
          reveal={live && animation !== "none" ? { unit: settings.streamUnit ?? "char", animation, ms } : undefined}
        />
      </div>
      <button
        onClick={() => setRun((n) => n + 1)}
        className="mt-1.5 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
      >
        Replay
      </button>
    </div>
  );
}
