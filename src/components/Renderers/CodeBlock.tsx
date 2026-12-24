import { useEffect, useState } from "react";
import { RawCode } from "./RawCode";
import { MermaidBlock } from "./MermaidBlock";
import { MathPlotBlock } from "./MathPlotBlock";
import { ChartBlock } from "./ChartBlock";
import { toChartData, type ChartData } from "@/lib/chart";

interface Props {
  language: string;
  code: string;
}

/** Watches for dark/light class changes on <html> and returns true when in light mode. */
export function useIsLightMode() {
  const [light, setLight] = useState(() =>
    document.documentElement.classList.contains("light"),
  );
  useEffect(() => {
    const obs = new MutationObserver(() => {
      setLight(document.documentElement.classList.contains("light"));
    });
    obs.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class"],
    });
    return () => obs.disconnect();
  }, []);
  return light;
}

export function CodeBlock({ language, code }: Props) {
  if (language === "mermaid") return <MermaidBlock source={code} />;
  if (language === "mathplot") return <MathPlotBlock spec={code} />;
  // A ```chart fence holding the same JSON `render_chart` takes. Models that
  // reach for a fence rather than the tool — and answers replayed from a
  // provider that dropped the tool call — still get a chart. Anything that is
  // not chartable falls through to being shown as the JSON it is.
  if (language === "chart") {
    const data = parseChartFence(code);
    if (data) return <ChartBlock data={data} />;
  }
  return <RawCode language={language} code={code} />;
}

/** A ```chart fence's body, if it is JSON describing a chart. */
export function parseChartFence(code: string): ChartData | null {
  try {
    return toChartData(JSON.parse(code));
  } catch {
    return null;
  }
}
