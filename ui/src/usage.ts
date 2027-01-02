/** The bar at the bottom: what the chat used and cost. */

import { $ } from "./dom";
import type { Usage } from "./handwriting";
import { chat, count, currentModel, money, planName } from "./state";
import type { Provider, Role } from "./types";

/** The bar at the bottom: what this chat used and cost, and how full the model's context is. */
export function drawUsage() {
  const spent: { role: Role; provider: Provider | null; usage: Usage }[] = [];
  const spend = (role: Role, provider: Provider | null, usage: Usage | null) => { if (usage) spent.push({ role, provider, usage }); };
  chat.messages.forEach((m, i) => {
    if (m.role === "user") {
      // What reading its handwriting used.
      const reply = chat.messages[i + 1];
      return spend("vision", reply?.roles?.vision?.provider ?? reply?.provider ?? null, m.usage);
    }
    spend("tutor", m.provider, m.usage);
    for (const job of m.jobs) {
      spend(job.kind === "look" ? "vision" : "helper", job.provider, job.usage);
      spend("vision", m.roles?.vision?.provider ?? m.provider, job.sight);
    }
  });
  const used = spent.map((s) => s.usage);
  const sum = (of: (u: Usage) => number) => used.reduce((s, u) => s + of(u), 0);
  $("tokens").textContent = `${count(sum((u) => u.prompt_tokens))} in · ${count(sum((u) => u.completion_tokens))} out`;

  // Replies saved before this was recorded don't say.
  const last = chat.messages.findLast((m) => m.role === "assistant" && m.usage);
  const context = last?.usage?.context || 0;
  // Some say how large it is with each reply, rather than in their list of models.
  const limit = currentModel()?.context || (last?.model === chat.choice.model ? last?.usage?.limit : 0) || 0;
  const share = limit ? context / limit : 0;
  const full = share && share < 0.01 ? "<1%" : `${Math.round(share * 100)}%`;
  $("context").textContent = !chat.messages.length ? (limit ? `0 / ${count(limit)}` : "—")
    : !context ? "—" : limit ? `${count(context)} / ${count(limit)} (${full})` : count(context);
  const ring = $("context-ring");
  ring.hidden = !limit;
  ring.style.setProperty("--share", `${Math.min(share, 1) * 100}%`);
  ring.toggleAttribute("data-full", share > 0.8);

  // What a plan paid for has no price of its own.
  const byPlan = (s: { provider: Provider | null; usage: Usage }) => !!planName(s.provider) && s.usage.cost === null;
  const paid = spent.filter((s) => !byPlan(s)).map((s) => s.usage);
  const covered = spent.find(byPlan)?.provider;
  const plan = planName(covered ?? (used.length ? null : chat.choice.provider));
  const priced = paid.filter((u) => u.cost !== null);
  // Some providers report no prices: say so rather than show too little as the total.
  const cost = priced.reduce((s, u) => s + u.cost!, 0);
  const rest = priced.length === paid.length ? money(cost) : priced.length ? `${money(cost)} + unpriced` : "not reported";
  $("cost").textContent = !plan ? rest : paid.length ? `${rest} + ${plan}` : plan;

  const each = (["tutor", "helper", "vision"] as const).flatMap((role) => {
    const own = spent.filter((s) => s.role === role);
    if (!own.length) return [];
    const total = own.reduce((s, { usage }) => s + usage.prompt_tokens + usage.completion_tokens, 0);
    const price = own.some((s) => s.usage.cost !== null) ? money(own.reduce((s, { usage }) => s + (usage.cost ?? 0), 0)) : planName(own[0].provider) || "price not reported";
    return [`${role === "tutor" ? "Tutor" : role === "helper" ? "Helper" : "Vision"}: ${count(total)} tokens, ${price}`];
  });
  $("cost").parentElement!.title = ["Cost of this chat", ...each].join("\n");
}
