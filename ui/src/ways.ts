/** Which ways of answering the student has used on this device, for the tutor to suggest what suits them. */

export type Way = "pen" | "photo" | "dictation";
interface Used { times: number; last: number }

const KEY = "ways";

export function waysUsed(): Partial<Record<Way, Used>> {
  const out: Partial<Record<Way, Used>> = {};
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "{}") ?? {};
    for (const way of ["pen", "photo", "dictation"] as const) {
      const { times, last } = saved[way] ?? {};
      if (Number.isSafeInteger(times) && Number.isSafeInteger(last) && times > 0 && last > 0) out[way] = { times, last };
    }
  } catch { /* nothing known */ }
  return out;
}

export function used(way: Way) {
  const all = waysUsed();
  all[way] = { times: (all[way]?.times ?? 0) + 1, last: Date.now() };
  localStorage.setItem(KEY, JSON.stringify(all));
}
