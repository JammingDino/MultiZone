import { House, Sparkles } from "lucide-react";
import { personColour } from "@/lib/boardLive";
import { guestIcon } from "@/lib/guestIcons";

/** The colour a guest's name, avatar and messages are drawn from, the same on every screen: set it where `--who` is read. */
export const whoStyle = (id: string) => ({ "--who": personColour(id) }) as React.CSSProperties;

/** Someone in a shared chat: a guest's icon in their colour, the host, or the agent. */
export function PersonAvatar({ kind = "guest", id = "", icon, title, className = "h-7 w-7" }: {
  kind?: "guest" | "host" | "agent" | "me";
  id?: string;
  icon?: string | null;
  title?: string;
  className?: string;
}) {
  const Icon = kind === "host" ? House : kind === "agent" ? Sparkles : guestIcon(icon);
  return (
    <span className={`mz-who-avatar flex flex-shrink-0 items-center justify-center rounded-lg ${className}`} data-kind={kind} title={title} style={kind === "guest" ? whoStyle(id) : undefined}>
      <Icon className="h-[55%] w-[55%]" aria-hidden />
    </span>
  );
}
