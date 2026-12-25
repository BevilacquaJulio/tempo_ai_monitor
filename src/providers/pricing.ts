import type { SessionRecord } from './types'

/** Public API reference rates in USD per 1M tokens. Used strictly for local API-equivalent estimates, never subscription billing. */
interface ModelRate {
  input: number
  output: number
  cacheRead: number
  cacheWrite: number
}

const rate = (input: number, output: number, cacheRead: number, cacheWrite: number): ModelRate => ({ input, output, cacheRead, cacheWrite })

/**
 * Standard rates checked on 2026-12-25 against platform.claude.com/docs/en/about-claude/pricing and developers.openai.com/api/docs/pricing.
 * Names are exact on purpose: a new model shows no cost until its price is added, instead of inheriting an old one.
 * shortcut: Claude cache writes use the 1-hour price Claude Code pays on subscriptions, split 5-minute writes if API-key users need precision.
 * shortcut: Haiku 5.5 (up to 100K) and GPT (up to 272K) use the short-prompt price, read tokens per request if longer prompts become common.
 */
const RATES = new Map<string, ModelRate>([
  ['claude-fable-5-2', rate(8, 40, 0.2, 16)],
  ['claude-mythos-5-2', rate(8, 40, 0.2, 16)],
  ['claude-fable-5-1', rate(10, 50, 0.25, 20)],
  ['claude-mythos-5-1', rate(10, 50, 0.25, 20)],
  ['claude-fable-5', rate(10, 50, 1, 20)],
  ['claude-mythos-5', rate(10, 50, 1, 20)],
  ['claude-opus-5-6', rate(4, 20, 0.2, 8)],
  ['claude-opus-5-5', rate(4, 20, 0.2, 8)],
  ['claude-opus-5', rate(5, 25, 0.5, 10)],
  ['claude-opus-4-8', rate(5, 25, 0.5, 10)],
  ['claude-opus-4-7', rate(5, 25, 0.5, 10)],
  ['claude-opus-4-6', rate(5, 25, 0.5, 10)],
  ['claude-opus-4-5', rate(5, 25, 0.5, 10)],
  ['claude-opus-4-1', rate(15, 75, 1.5, 30)],
  ['claude-opus-4', rate(15, 75, 1.5, 30)],
  ['claude-sonnet-5-6', rate(2, 10, 0.1, 4)],
  ['claude-sonnet-5-5', rate(2, 10, 0.1, 4)],
  ['claude-sonnet-5', rate(2, 10, 0.2, 4)],
  ['claude-sonnet-4-6', rate(3, 15, 0.3, 6)],
  ['claude-sonnet-4-5', rate(3, 15, 0.3, 6)],
  ['claude-sonnet-4', rate(3, 15, 0.3, 6)],
  ['claude-haiku-5-5', rate(0.1, 0.5, 0.01, 0.2)],
  ['claude-haiku-4-5', rate(1, 5, 0.1, 2)],
  ['gpt-6.3-astra', rate(8, 40, 0.4, 10)],
  ['gpt-6.2-astra', rate(8, 40, 0.4, 10)],
  ['gpt-6-astra', rate(10, 50, 1, 12.5)],
  ['gpt-6.2-sol', rate(2, 10, 0.1, 2.5)],
  ['gpt-6.1-sol', rate(2, 10, 0.1, 2.5)],
  ['gpt-6-sol', rate(2, 10, 0.2, 2.5)],
  ['gpt-6.1-terra', rate(1, 5, 0.05, 1.25)],
  ['gpt-6-luna', rate(0.1, 0.5, 0.01, 0.125)],
  ['gpt-5.6-sol', rate(5, 30, 0.5, 6.25)],
  ['gpt-5.6-terra', rate(2, 12, 0.2, 2.5)],
  ['gpt-5.6-luna', rate(0.2, 1.2, 0.02, 0.25)],
  ['gpt-5.5', rate(5, 30, 0.5, 5)],
  ['gpt-5.4', rate(2.5, 15, 0.25, 2.5)],
  ['gpt-5.4-mini', rate(0.75, 4.5, 0.075, 0.75)],
  ['gpt-5.4-nano', rate(0.2, 1.25, 0.02, 0.2)],
  ['gpt-5.3-codex', rate(1.75, 14, 0.175, 1.75)],
  ['gpt-5.2-codex', rate(1.75, 14, 0.175, 1.75)],
  ['gpt-5.2', rate(1.75, 14, 0.175, 1.75)],
  ['gpt-5.1-codex-max', rate(1.25, 10, 0.125, 1.25)],
  ['gpt-5.1-codex-mini', rate(0.25, 2, 0.025, 0.25)],
  ['gpt-5.1-codex', rate(1.25, 10, 0.125, 1.25)],
  ['gpt-5.1', rate(1.25, 10, 0.125, 1.25)],
  ['gpt-5-codex', rate(1.25, 10, 0.125, 1.25)],
  ['gpt-5', rate(1.25, 10, 0.125, 1.25)],
  ['gpt-5-mini', rate(0.25, 2, 0.025, 0.25)],
  ['gpt-5-nano', rate(0.05, 0.4, 0.005, 0.05)],
  ['codex-mini-latest', rate(1.5, 6, 0.375, 1.5)],
  ['gpt-4.1', rate(2, 8, 0.5, 2)],
  ['gpt-4.1-mini', rate(0.4, 1.6, 0.1, 0.4)],
  ['gpt-4o', rate(2.5, 10, 1.25, 2.5)],
  ['gpt-4o-mini', rate(0.15, 0.6, 0.075, 0.15)],
  ['o4-mini', rate(1.1, 4.4, 0.275, 1.1)],
  ['o3-mini', rate(1.1, 4.4, 0.55, 1.1)],
  ['o3', rate(2, 8, 0.5, 2)],
])

export function lookupRate(model: string | null): ModelRate | null {
  if (!model) return null
  const name = model.toLowerCase()
    .replace(/^.*(?=claude-)/, '') // Cloud prefix, such as "us.anthropic."
    .replace(/[-@]\d{8}.*$|-\d{4}-\d{2}-\d{2}$|-v\d.*$|\[.*$/, '') // Release date, cloud revision or "[1m]"
  return RATES.get(name) ?? null
}

function cacheParts(session: SessionRecord): { read: number; write: number } {
  if (typeof session.cacheReadTokens === 'number' || typeof session.cacheCreationTokens === 'number') {
    return {
      read: Math.max(0, session.cacheReadTokens ?? 0),
      write: Math.max(0, session.cacheCreationTokens ?? 0),
    }
  }
  return { read: Math.max(0, session.cacheTokens ?? 0), write: 0 }
}

export function estimateSessionCost(session: SessionRecord): number | null {
  const rate = lookupRate(session.model)
  if (!rate || session.totalTokens === null) return null
  const input = Math.max(0, session.inputTokens ?? 0)
  const output = Math.max(0, session.outputTokens ?? 0)
  const { read, write } = cacheParts(session)
  if (input + output + read + write === 0) return 0
  return (input * rate.input + output * rate.output + read * rate.cacheRead + write * rate.cacheWrite) / 1_000_000
}

export function estimateSessionCacheSavings(session: SessionRecord): number | null {
  const rate = lookupRate(session.model)
  if (!rate || session.totalTokens === null) return null
  const { read } = cacheParts(session)
  if (read === 0) return 0
  return (read * Math.max(0, rate.input - rate.cacheRead)) / 1_000_000
}

export interface CacheSummary {
  hitRate: number | null
  cacheRead: number
  cacheCreation: number
  savedUsd: number | null
}

export function summarizeCache(sessions: SessionRecord[]): CacheSummary {
  let promptDenominator = 0
  let cacheRead = 0
  let cacheCreation = 0
  let savedUsd = 0
  let anySaved = false
  for (const session of sessions) {
    if (session.totalTokens === null) continue
    const input = Math.max(0, session.inputTokens ?? 0)
    const { read, write } = cacheParts(session)
    promptDenominator += input + read + write
    cacheRead += read
    cacheCreation += write
    const saved = estimateSessionCacheSavings(session)
    if (saved !== null) {
      savedUsd += saved
      anySaved = true
    }
  }
  return {
    hitRate: promptDenominator > 0 ? (cacheRead / promptDenominator) * 100 : null,
    cacheRead,
    cacheCreation,
    savedUsd: anySaved ? savedUsd : null,
  }
}

export function summarizeCost(sessions: SessionRecord[]): number | null {
  let total = 0
  let known = false
  for (const session of sessions) {
    const cost = estimateSessionCost(session)
    if (cost !== null) {
      total += cost
      known = true
    }
  }
  return known ? total : null
}

/** Sessions with tokens but no known price, which the total cost leaves out. */
export function countUnpriced(sessions: SessionRecord[]): number {
  return sessions.filter((session) => session.totalTokens !== null && !lookupRate(session.model)).length
}
