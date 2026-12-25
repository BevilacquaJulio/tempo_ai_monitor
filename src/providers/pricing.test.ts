import { expect, it } from 'vitest'
import type { SessionRecord } from './types'
import { countUnpriced, estimateSessionCost, lookupRate, summarizeCache, summarizeCost } from './pricing'

function makeSession(overrides: Partial<SessionRecord> = {}): SessionRecord {
  return {
    id: 's1',
    providerId: 'claude',
    projectName: 'tempo-ai',
    model: 'claude-sonnet-4-5-20250929',
    startedAt: null,
    lastActivityAt: '2026-11-20T12:00:00Z',
    inputTokens: 100_000,
    outputTokens: 50_000,
    cacheReadTokens: 800_000,
    cacheCreationTokens: 100_000,
    cacheTokens: 900_000,
    totalTokens: 1_050_000,
    source: 'local',
    updatedAt: '2026-11-20T12:00:00Z',
    ...overrides,
  }
}

it('estimates API-equivalent cost for Claude and Codex models and returns null for unknown models', () => {
  // Sonnet 4.5: 0.1M * $3 + 0.05M * $15 + 0.8M * $0.30 + 0.1M * $6 (1-hour write) = 0.30 + 0.75 + 0.24 + 0.60 = $1.89
  expect(estimateSessionCost(makeSession())).toBeCloseTo(1.89, 4)

  // GPT-6.3 Astra: 0.2M * $8 + 0.1M * $40 + 0.8M * $0.40 = 1.60 + 4.00 + 0.32 = $5.92
  const codex = makeSession({
    providerId: 'codex',
    model: 'gpt-6.3-astra',
    inputTokens: 200_000,
    outputTokens: 100_000,
    cacheReadTokens: 800_000,
    cacheCreationTokens: 0,
    cacheTokens: 800_000,
    totalTokens: 1_100_000,
  })
  expect(estimateSessionCost(codex)).toBeCloseTo(5.92, 4)

  expect(lookupRate('unknown-local-model')).toBeNull()
  expect(estimateSessionCost(makeSession({ model: 'unknown-local-model' }))).toBeNull()
  expect(estimateSessionCost(makeSession({ totalTokens: null }))).toBeNull()
})

it('prices each version on its own and never lends an old price to an unknown model', () => {
  expect(lookupRate('claude-opus-5-6')).toEqual({ input: 4, output: 20, cacheRead: 0.2, cacheWrite: 8 })
  expect(lookupRate('claude-opus-5')?.input).toBe(5)
  expect(lookupRate('claude-opus-4-1-20250805')?.input).toBe(15)
  expect(lookupRate('claude-haiku-5-5')?.input).toBe(0.1)
  expect(lookupRate('claude-fable-5-2')?.output).toBe(40)
  expect(lookupRate('gpt-5.3-codex')?.input).toBe(1.75)

  for (const alias of ['claude-opus-4-6[1m]', 'us.anthropic.claude-opus-4-6-v1:0', 'claude-opus-4-6@20260205']) {
    expect(lookupRate(alias)).toBe(lookupRate('claude-opus-4-6'))
  }
  for (const unknown of ['claude-opus-5-9', 'gpt-9-sol', 'gpt-5.5-pro', 'codex-auto-review', 'constructor']) {
    expect(lookupRate(unknown)).toBeNull()
  }
  expect(countUnpriced([makeSession(), makeSession({ model: 'codex-auto-review' }), makeSession({ model: null, totalTokens: null })])).toBe(1)
})

it('computes prompt cache hit rate and estimated USD savings', () => {
  const summary = summarizeCache([makeSession()])
  // cacheRead / (input + cacheRead + cacheCreation) = 800k / (100k + 800k + 100k) = 80%
  expect(summary.hitRate).toBeCloseTo(80, 2)
  expect(summary.cacheRead).toBe(800_000)
  expect(summary.cacheCreation).toBe(100_000)
  // Saved: 0.8M * ($3 - $0.30) = $2.16
  expect(summary.savedUsd).toBeCloseTo(2.16, 4)
  expect(summarizeCost([makeSession({ totalTokens: null })])).toBeNull()
})
