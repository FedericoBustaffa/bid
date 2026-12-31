/** Places a dependency graph in rows, each concept below everything it requires. Sizes are in rem,
 so that the graph follows the interface's text. */

export interface Input { id: string; requires: string[]; width: number }
export interface Placed { width: number; height: number; at: Map<string, { x: number; y: number }>; edges: { from: string; to: string; path: string }[] }

const GAP = { x: 1.6, y: 3.2 };
const MARGIN = 1.75;
/** Half as wide as the head of an arrow, and as long. */
const HEAD = 0.42;

interface Slot { id: string; width: number; x: number; up: Slot[]; down: Slot[] }

export function layout(nodes: Input[], height: number): Placed {
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const row = new Map<string, number>();
  const visiting = new Set<string>();
  const rowOf = (id: string): number => {
    const known = row.get(id);
    if (known !== undefined) return known;
    if (visiting.has(id)) return 0; // a loop in the data: break it here
    visiting.add(id);
    const above = byId.get(id)!.requires.filter((r) => byId.has(r)).map((r) => rowOf(r) + 1);
    const value = Math.max(0, ...above);
    row.set(id, value);
    return value;
  };
  nodes.forEach((n) => rowOf(n.id));

  // A link that skips rows gets an empty slot in each, so it isn't drawn over a concept.
  const rows: Slot[][] = Array.from({ length: Math.max(0, ...row.values()) + 1 }, () => []);
  const slots = new Map<string, Slot>();
  const slot = (id: string, width: number, at: number): Slot => {
    const made = { id, width, x: 0, up: [], down: [] };
    rows[at].push(made);
    return made;
  };
  for (const n of nodes) slots.set(n.id, slot(n.id, n.width, row.get(n.id)!));
  const chains: { from: string; to: string; chain: Slot[] }[] = [];
  for (const n of nodes) {
    for (const from of n.requires) {
      if (!byId.has(from) || row.get(from)! >= row.get(n.id)!) continue;
      const chain = [slots.get(from)!];
      for (let r = row.get(from)! + 1; r < row.get(n.id)!; r++) chain.push(slot("", 0.8, r));
      chain.push(slots.get(n.id)!);
      for (let i = 1; i < chain.length; i++) {
        chain[i].up.push(chain[i - 1]);
        chain[i - 1].down.push(chain[i]);
      }
      chains.push({ from, to: n.id, chain });
    }
  }

  // Pull each slot towards its neighbours, reordering a row to match, then spread overlaps.
  const spread = (line: Slot[]) => {
    const wanted = line.map((s) => s.x);
    for (let i = 1; i < line.length; i++) {
      line[i].x = Math.max(line[i].x, line[i - 1].x + (line[i - 1].width + line[i].width) / 2 + GAP.x);
    }
    const shift = line.reduce((sum, s, i) => sum + s.x - wanted[i], 0) / (line.length || 1);
    line.forEach((s) => (s.x -= shift));
  };
  rows.forEach((line) => { line.forEach((s, i) => (s.x = i)); spread(line); });
  const pull = (line: Slot[], side: "up" | "down") => {
    for (const s of line) {
      if (s[side].length) s.x = s[side].reduce((sum, n) => sum + n.x, 0) / s[side].length;
    }
    line.sort((a, b) => a.x - b.x);
    spread(line);
  };
  for (let pass = 0; pass < 12; pass++) {
    rows.slice(1).forEach((line) => pull(line, "up"));
    if (pass < 11) rows.slice(0, -1).reverse().forEach((line) => pull(line, "down"));
  }

  const all = rows.flat();
  const left = Math.min(...all.map((s) => s.x - s.width / 2)) - MARGIN;
  all.forEach((s) => (s.x = Math.round((s.x - left) * 100) / 100));
  const top = (r: number) => MARGIN + r * (height + GAP.y);
  const at = new Map([...slots].map(([id, s]) => [id, { x: s.x - s.width / 2, y: top(row.get(id)!) }]));
  const edges = chains.map(({ from, to, chain }) => {
    let path = "";
    chain.forEach((s, i) => {
      const y = top(row.get(from)! + i);
      if (i === 0) {
        path = `M${s.x} ${y + height}`;
        return;
      }
      const start = y - GAP.y;
      const before = chain[i - 1].x;
      const last = i === chain.length - 1;
      const end = last ? y - 0.15 : y;
      path += `C${before} ${start + GAP.y * 0.55} ${s.x} ${start + GAP.y * 0.4} ${s.x} ${end}`;
      path += last ? `M${s.x - HEAD} ${end - HEAD}L${s.x} ${end}L${s.x + HEAD} ${end - HEAD}` : `L${s.x} ${y + height}`;
    });
    return { from, to, path };
  });
  return {
    width: Math.max(...all.map((s) => s.x + s.width / 2)) + MARGIN,
    height: top(rows.length - 1) + height + MARGIN,
    at,
    edges,
  };
}
