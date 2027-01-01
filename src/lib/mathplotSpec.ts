// The text of a ```mathplot block, read into plot props. Apart from MathPlotBlock so a script test can load it.
import type { MathPlotData, PlotCurve } from "@/components/Renderers/MathPlotBlock";

/** Parse YAML-ish spec used by legacy ```mathplot fenced code blocks. */
export function parseSpec(text: string): MathPlotData | { error: string } {
  const lines = text.split(/\r?\n/);
  const out: Partial<MathPlotData> & { functions: PlotCurve[] } = {
    functions: [],
  };
  let inFunctions = false;
  let current: { fn?: string; color?: string } | null = null;

  function pushCurrent() {
    if (current && current.fn) {
      out.functions.push({ type: "linear", fn: current.fn, color: current.color });
    }
    current = null;
  }

  function parseRange(raw: string): [number, number] | null {
    const m = raw.match(/\[\s*(-?\d+(?:\.\d+)?)\s*,\s*(-?\d+(?:\.\d+)?)\s*\]/);
    if (!m) return null;
    return [parseFloat(m[1]), parseFloat(m[2])];
  }

  for (const raw of lines) {
    const line = raw.trimEnd();
    if (!line.trim()) continue;
    if (!inFunctions) {
      const m = line.match(/^(\w+):\s*(.*)$/);
      if (!m) continue;
      const [, key, value] = m;
      if (key === "title") out.title = value.replace(/^["']|["']$/g, "");
      else if (key === "xLabel") out.xLabel = value;
      else if (key === "yLabel") out.yLabel = value;
      else if (key === "xRange") {
        const r = parseRange(value);
        if (r) out.xRange = r;
      } else if (key === "yRange") {
        const r = parseRange(value);
        if (r) out.yRange = r;
      } else if (key === "functions") {
        inFunctions = true;
      }
    } else {
      const item = line.match(/^\s*-\s*fn:\s*(.+)$/);
      const cont = line.match(/^\s+(\w+):\s*(.+)$/);
      if (item) {
        pushCurrent();
        current = { fn: item[1].replace(/^["']|["']$/g, "") };
      } else if (cont && current) {
        const [, key, value] = cont;
        const clean = value.replace(/^["']|["']$/g, "");
        if (key === "fn") current.fn = clean;
        else if (key === "color") current.color = clean;
      }
    }
  }
  pushCurrent();

  if (out.functions.length === 0) {
    return { error: "mathplot requires at least one function" };
  }
  return out as MathPlotData;
}
