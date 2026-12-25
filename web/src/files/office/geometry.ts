// The outlines of the shapes slides are made of, as SVG path data in the shape's own box. A
// shape not listed is drawn as its box.

type Adj = Record<string, number>;

const polygon = (points: [number, number][]) => `M${points.map((p) => p.join(" ")).join("L")}Z`;

export const OPEN = new Set(["line", "straightConnector1", "bentConnector2", "bentConnector3", "curvedConnector2", "curvedConnector3", "arc", "leftBrace", "rightBrace", "leftBracket", "rightBracket"]);

export function outline(name: string, w: number, h: number, adj: Adj = {}): string {
  const short = Math.min(w, h);
  const a = (key: string, other: number) => (adj[key] ?? adj.adj ?? other) / 100000;
  const box = polygon([[0, 0], [w, 0], [w, h], [0, h]]);
  const rounded = (r: number) =>
    `M${r} 0H${w - r}A${r} ${r} 0 0 1 ${w} ${r}V${h - r}A${r} ${r} 0 0 1 ${w - r} ${h}H${r}A${r} ${r} 0 0 1 0 ${h - r}V${r}A${r} ${r} 0 0 1 ${r} 0Z`;
  const ellipse = `M0 ${h / 2}A${w / 2} ${h / 2} 0 1 1 ${w} ${h / 2}A${w / 2} ${h / 2} 0 1 1 0 ${h / 2}Z`;
  const callout = (body: string) => {
    const tx = w / 2 + (w * (adj.adj1 ?? -20833)) / 100000;
    const ty = h / 2 + (h * (adj.adj2 ?? 62500)) / 100000;
    const base = ty > h / 2 ? h * 0.95 : h * 0.05;
    return `${body}M${w * 0.3} ${base}L${tx} ${ty}L${w * 0.5} ${base}Z`;
  };
  switch (name) {
    case "ellipse":
    case "flowChartConnector":
    case "cloud":
      return ellipse;
    case "roundRect":
    case "flowChartAlternateProcess":
    case "round2SameRect":
      return rounded(short * a("adj", 16667));
    case "flowChartTerminator":
      return rounded(short / 2);
    case "triangle":
      return polygon([[w * a("adj", 50000), 0], [w, h], [0, h]]);
    case "rtTriangle":
      return polygon([[0, 0], [w, h], [0, h]]);
    case "diamond":
    case "flowChartDecision":
      return polygon([[w / 2, 0], [w, h / 2], [w / 2, h], [0, h / 2]]);
    case "parallelogram":
    case "flowChartInputOutput": {
      const d = Math.min(w, short * a("adj", 25000));
      return polygon([[d, 0], [w, 0], [w - d, h], [0, h]]);
    }
    case "trapezoid": {
      const d = Math.min(w / 2, short * a("adj", 25000));
      return polygon([[d, 0], [w - d, 0], [w, h], [0, h]]);
    }
    case "pentagon":
      return polygon([[w / 2, 0], [w, h * 0.38], [w * 0.81, h], [w * 0.19, h], [0, h * 0.38]]);
    case "hexagon": {
      const d = Math.min(w / 2, short * a("adj", 25000));
      return polygon([[d, 0], [w - d, 0], [w, h / 2], [w - d, h], [d, h], [0, h / 2]]);
    }
    case "octagon": {
      const d = short * a("adj", 29289);
      return polygon([[d, 0], [w - d, 0], [w, d], [w, h - d], [w - d, h], [d, h], [0, h - d], [0, d]]);
    }
    case "plus": {
      const d = short * a("adj", 25000);
      return polygon([[d, 0], [w - d, 0], [w - d, d], [w, d], [w, h - d], [w - d, h - d], [w - d, h], [d, h], [d, h - d], [0, h - d], [0, d], [d, d]]);
    }
    case "rightArrow":
    case "leftArrow": {
      const half = (h * a("adj1", 50000)) / 2;
      const head = Math.min(w, short * a("adj2", 50000));
      const x = (v: number) => (name === "leftArrow" ? w - v : v);
      return polygon([[x(0), h / 2 - half], [x(w - head), h / 2 - half], [x(w - head), 0], [x(w), h / 2], [x(w - head), h], [x(w - head), h / 2 + half], [x(0), h / 2 + half]]);
    }
    case "downArrow":
    case "upArrow": {
      const half = (w * a("adj1", 50000)) / 2;
      const head = Math.min(h, short * a("adj2", 50000));
      const y = (v: number) => (name === "upArrow" ? h - v : v);
      return polygon([[w / 2 - half, y(0)], [w / 2 - half, y(h - head)], [0, y(h - head)], [w / 2, y(h)], [w, y(h - head)], [w / 2 + half, y(h - head)], [w / 2 + half, y(0)]]);
    }
    case "leftRightArrow": {
      const half = (h * a("adj1", 50000)) / 2;
      const head = Math.min(w / 2, short * a("adj2", 50000));
      return polygon([[0, h / 2], [head, 0], [head, h / 2 - half], [w - head, h / 2 - half], [w - head, 0], [w, h / 2], [w - head, h], [w - head, h / 2 + half], [head, h / 2 + half], [head, h]]);
    }
    case "upDownArrow": {
      const half = (w * a("adj1", 50000)) / 2;
      const head = Math.min(h / 2, short * a("adj2", 50000));
      return polygon([[w / 2, 0], [w, head], [w / 2 + half, head], [w / 2 + half, h - head], [w, h - head], [w / 2, h], [0, h - head], [w / 2 - half, h - head], [w / 2 - half, head], [0, head]]);
    }
    case "chevron":
    case "homePlate": {
      const d = Math.min(w, short * a("adj", 50000));
      const points: [number, number][] = [[0, 0], [w - d, 0], [w, h / 2], [w - d, h], [0, h]];
      if (name === "chevron") points.push([d, h / 2]);
      return polygon(points);
    }
    case "snip1Rect":
    case "flowChartPunchedCard": {
      const d = short * a("adj", 16667);
      return polygon([[0, 0], [w - d, 0], [w, d], [w, h], [0, h]]);
    }
    case "flowChartDocument":
      return `M0 0H${w}V${h * 0.85}C${w * 0.7} ${h * 0.7} ${w * 0.35} ${h * 1.1} 0 ${h * 0.92}Z`;
    case "can": {
      const r = Math.min(h / 4, (w * a("adj", 25000)) / 2);
      return `M0 ${r}A${w / 2} ${r} 0 0 1 ${w} ${r}V${h - r}A${w / 2} ${r} 0 0 1 0 ${h - r}ZM0 ${r}A${w / 2} ${r} 0 0 0 ${w} ${r}`;
    }
    case "donut": {
      const d = Math.min(short / 2, short * a("adj", 25000));
      return `${ellipse}M${d} ${h / 2}A${w / 2 - d} ${h / 2 - d} 0 1 0 ${w - d} ${h / 2}A${w / 2 - d} ${h / 2 - d} 0 1 0 ${d} ${h / 2}Z`;
    }
    case "star5":
      return polygon(
        Array.from({ length: 10 }, (_, i) => {
          const angle = (Math.PI * i) / 5 - Math.PI / 2;
          const r = i % 2 ? 0.2 : 0.52;
          return [w * (0.5 + r * Math.cos(angle)), h * (0.53 + r * Math.sin(angle))] as [number, number];
        }),
      );
    case "wedgeRectCallout":
      return callout(box);
    case "wedgeRoundRectCallout":
      return callout(rounded(short * 0.167));
    case "wedgeEllipseCallout":
      return callout(ellipse);
    case "line":
    case "straightConnector1":
      return `M0 0L${w} ${h}`;
    case "bentConnector2":
      return `M0 0H${w}V${h}`;
    case "bentConnector3": {
      const x = w * a("adj1", 50000);
      return `M0 0H${x}V${h}H${w}`;
    }
    case "curvedConnector2":
      return `M0 0Q${w} 0 ${w} ${h}`;
    case "curvedConnector3":
      return `M0 0C${w / 2} 0 ${w / 2} ${h} ${w} ${h}`;
    case "arc":
      return `M${w / 2} 0A${w / 2} ${h / 2} 0 0 1 ${w} ${h / 2}`;
    case "leftBracket":
      return `M${w} 0Q0 0 0 ${h * 0.1}V${h * 0.9}Q0 ${h} ${w} ${h}`;
    case "rightBracket":
      return `M0 0Q${w} 0 ${w} ${h * 0.1}V${h * 0.9}Q${w} ${h} 0 ${h}`;
    case "leftBrace":
      return `M${w} 0Q${w / 2} 0 ${w / 2} ${h * 0.1}V${h * 0.4}Q${w / 2} ${h / 2} 0 ${h / 2}Q${w / 2} ${h / 2} ${w / 2} ${h * 0.6}V${h * 0.9}Q${w / 2} ${h} ${w} ${h}`;
    case "rightBrace":
      return `M0 0Q${w / 2} 0 ${w / 2} ${h * 0.1}V${h * 0.4}Q${w / 2} ${h / 2} ${w} ${h / 2}Q${w / 2} ${h / 2} ${w / 2} ${h * 0.6}V${h * 0.9}Q${w / 2} ${h} 0 ${h}`;
    default:
      return box;
  }
}
