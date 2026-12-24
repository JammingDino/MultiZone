/** What models write after ``` , as the highlighter names it. It knows a short name only once that language has been loaded. */
const NAMES: Record<string, string> = {
  "c#": "csharp", cs: "csharp", "c++": "cpp", cc: "cpp", hpp: "cpp", h: "c", "f#": "fsharp", "objective-c": "objectivec", objc: "objectivec",
  "vb.net": "vbnet", vb: "vbnet", js: "javascript", mjs: "javascript", cjs: "javascript", node: "javascript", ts: "typescript", mts: "typescript",
  py: "python", py3: "python", python3: "python", rb: "ruby", rs: "rust", golang: "go", kt: "kotlin", kts: "kotlin", hs: "haskell", ex: "elixir", pl: "perl",
  sh: "bash", shell: "bash", zsh: "bash", console: "bash", ps: "powershell", ps1: "powershell", pwsh: "powershell", bat: "batch", cmd: "batch",
  html: "markup", xml: "markup", svg: "markup", vue: "markup", svelte: "markup", md: "markdown", tex: "latex", yml: "yaml", jsonc: "json5", dockerfile: "docker", make: "makefile",
  gql: "graphql", proto: "protobuf", tf: "hcl", terraform: "hcl", patch: "diff",
};

export function codeLanguage(written: string): string {
  const name = written.toLowerCase();
  return Object.hasOwn(NAMES, name) ? NAMES[name] : name; // a fence can say "constructor"
}
