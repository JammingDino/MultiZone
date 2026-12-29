// The page's first script. It is small, so it runs while the app's own megabyte and a half is still being fetched and
// parsed, and asks for what the first screen draws: the answers are there when the app starts (lib/useAppData.ts).
import "@/lib/plainHttp";
import { browserRemoteOrigin, needsPairing, readAhead } from "@/lib/remote/transport";
import { insist } from "@/lib/insist";
import { phoneNow } from "@/lib/mobileLayout";
import { startSplash } from "@/lib/bootSplash";
import { chatOf, focusedGroup, parseLayout, TAB_LAYOUT_KEY } from "@/lib/tabLayout";

if (location.hash !== "#quick" && !needsPairing()) {
  startSplash();
  // Argument for argument what lib/tauri.ts sends: one that differs is only asked twice.
  for (const c of ["list_providers", "list_chats", "list_projects", "list_generated_icons", "list_tags", "list_skills", "list_mcp_servers", "list_interrupted_runs"]) readAhead(c);
  readAhead("list_zones", { all: true });
  for (const key of ["theme", "app_settings", "ui", "default_zone_id"]) readAhead("get_setting", { key });
  try {
    const layout = parseLayout(JSON.parse(localStorage.getItem(TAB_LAYOUT_KEY) ?? "null"));
    const chatId = layout && chatOf(focusedGroup(layout).active);
    if (chatId) for (const c of ["get_messages", "get_chat_tags", "get_chat_zones", "pending_plan", "plan_tree"]) readAhead(c, { chatId });
  } catch { /* no layout kept: the app asks once it knows */ }
}
const main = () => import("./main");
// Fetched beside main, not after it: a wide window draws the tiles first (main.tsx waits for them).
if (!phoneNow()) void import("@/components/Chat/Tiles").catch(() => {});
void (browserRemoteOrigin() ? insist(main) : main()); // a link that drops here left the start picture up for good
