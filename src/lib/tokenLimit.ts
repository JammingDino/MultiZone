/** A chat's token limit and whose it is, as `limit_in` in the backend has it: the chat's own, else its project's,
 *  else the app's. 0 is no limit. */
export function tokenLimit(own: number | null | undefined, project: number | null | undefined, app: number) {
  const from: "chat" | "project" | "app" = own != null ? "chat" : project != null ? "project" : "app";
  return { cap: own ?? project ?? app, from };
}
