/**
 * LLM client. Dispatches on the `aiProvider` setting between the
 * Anthropic Messages API, OpenRouter (OpenAI-chat-compatible), and
 * Google's Gemini `generateContent` API.
 * Browser-direct calls — the user's API key lives in local settings
 * and is sent on every request from the client. Documented as a
 * security tradeoff in PROJECT.md; users opt in by enabling AI
 * features and pasting their own key.
 *
 * Failure envelope (both providers): every failure surfaces as an
 * `LlmError` with a user-facing message and a `kind` for branching.
 * Transient statuses (429/408/5xx incl. Anthropic's 529 "overloaded")
 * get ONE automatic retry after a short pause; a 400 rejecting a
 * sampling parameter retries once without `temperature` (the newest
 * Claude models refuse it — directly and through OpenRouter alike);
 * safety declines (Anthropic `stop_reason: 'refusal'`, OpenRouter
 * moderation 403 / `finish_reason: 'content_filter'`) are `'refusal'`-
 * kind errors that explain themselves instead of masquerading as empty
 * responses; every request carries a hard timeout so a hung connection
 * can't spin the AI activity indicator forever.
 */

import { settings } from '../settings.js';
import { getElectronHost } from '../host/index.js';
import { ANTHROPIC_MESSAGES_URL, OPENROUTER_CHAT_URL, GEMINI_GENERATE_URL } from './llm-endpoints.js';
import { showToast } from '../toast.js';
import { postNotice } from '../status-notices.js';
import { roundModeActive } from '../round-mode/round-mode.js';

/** Anthropic multipart content blocks (vision support). A text-only
 *  message can be a plain string; messages with images use the
 *  block-array form: `[{ type: 'text', text }, { type: 'image', ... }]`.
 *  Block ordering matters — Anthropic recommends placing images
 *  before the text instruction in multimodal prompts. */
export type LlmContentBlock =
  | { type: 'text'; text: string }
  | {
      type: 'image';
      source: {
        type: 'base64';
        /** MIME type of the inlined bytes. Anthropic supports the common
         *  raster formats — `image/png`, `image/jpeg`, `image/gif`,
         *  `image/webp`. SVG / EMF / TIFF aren't supported by the
         *  vision API; callers should fall back gracefully. */
        media_type: string;
        /** Raw base64 (no `data:` prefix). */
        data: string;
      };
    };

/** Raster formats the vision API accepts. SVG / EMF / TIFF aren't
 *  supported; callers should filter and fall back gracefully. */
export const VISION_MEDIA_TYPES: ReadonlySet<string> = new Set([
  'image/png',
  'image/jpeg',
  'image/gif',
  'image/webp',
]);

export interface LlmMessage {
  role: 'user' | 'assistant';
  content: string | LlmContentBlock[];
}

export interface LlmRequest {
  apiKey: string;
  /** Default `claude-sonnet-4-6`; callers can override. */
  model?: string;
  /** Max tokens to generate. Defaults to a sane chat-reply size. */
  maxTokens?: number;
  /** Sampling temperature. Omit to use the provider's default; set low
   *  (e.g. 0) for deterministic, thorough extraction tasks. Best-effort:
   *  the newest Claude models reject sampling parameters, and the client
   *  silently retries without it rather than failing the request. */
  temperature?: number;
  /** System prompt. Falls back to the explainer-flavored default. */
  system?: string;
  messages: LlmMessage[];
  /** Stream the reply: called with the full text so far each time more
   *  arrives. The returned reply is the same as without streaming. */
  onText?: (soFar: string) => void;
  /** Which feature family is calling. `'cite'` calls go to the
   *  downloadable local model when the "Use a local model for cites"
   *  setting is on; everything else always uses the selected provider. */
  route?: LlmRoute;
}

export type LlmRoute = 'cite' | 'dictation' | 'repair-formatting';

/** The routes Round Mode leaves open; a request on any other route is
 *  refused while it is on. User-facing text never lists these: it names
 *  the features that are blocked instead. */
export const ROUND_MODE_OPEN_ROUTES = new Set<string>(['cite', 'dictation', 'repair-formatting']);

export const ROUND_MODE_AI_MESSAGE = 'Round Mode is on, so this AI feature is blocked. Turn Round Mode off to use it.';

/** Whether Round Mode refuses a request on this route right now. */
export function roundModeBlocksAi(route: LlmRoute | undefined): boolean {
  return roundModeActive() && !(route !== undefined && ROUND_MODE_OPEN_ROUTES.has(route));
}

export interface LlmReply {
  text: string;
  /** The API's `stop_reason` — `'max_tokens'` means the output was
   *  truncated by the token limit (i.e. likely invalid/cut-off JSON). */
  stopReason?: string;
}

/** The single source of truth for which Claude model the app talks to.
 *  Bump this one constant on a model deprecation (and ship a release);
 *  `modelMarkerName` in `translate.ts` derives its label from the id, so
 *  it usually needs no change. Users can also override per-install via
 *  the `aiModelOverride` setting (see `resolveAiModel`). */
export const DEFAULT_MODEL = 'claude-sonnet-4-6';
/** The single source of truth for which Gemini model the app talks to
 *  when `aiProvider === 'gemini'`. Users can override per-install via
 *  the `geminiModel` setting (see `resolveAiModel`). */
export const DEFAULT_GEMINI_MODEL = 'gemini-2.5-flash';
/** Floor for the user-configurable output budget. Reasoning models
 *  count hidden thinking tokens against `max_tokens`, so anything below
 *  this can leave no room for the actual reply (empty content, a
 *  `finish_reason: length` cut-off). */
const MIN_MAX_TOKENS = 1024;
const ANTHROPIC_VERSION = '2023-06-01';

/** The output-token ceiling for calls that don't set their own, from the
 *  `aiMaxTokens` setting and never below the floor. Shared by both
 *  providers so cite/explain/flashcards/image-alt behave the same. */
function defaultMaxTokens(): number {
  const n = Math.round(settings.get('aiMaxTokens'));
  return Number.isFinite(n) ? Math.max(MIN_MAX_TOKENS, n) : MIN_MAX_TOKENS;
}

/** Loosely validate a model id before trusting a user override: no
 *  whitespace, a plausible length, and only the characters model ids use.
 *  Garbage reverts to the default; a well-formed-but-retired id still
 *  reaches the API, which surfaces a friendly `'model'` error. */
function isPlausibleModelId(s: string): boolean {
  return /^[A-Za-z0-9][A-Za-z0-9._-]{2,}$/.test(s);
}

/** The model the app should use: for OpenRouter, the user's configured
 *  `openrouterModel` verbatim; for Gemini, `geminiModel` when it looks
 *  valid, otherwise `DEFAULT_GEMINI_MODEL`; for Anthropic, the
 *  `aiModelOverride` when it looks valid, otherwise `DEFAULT_MODEL`.
 *  Single resolver so every AI feature (cite, explain, translate,
 *  flashcards, image) stays in sync. */
export function resolveAiModel(): string {
  const provider = settings.get('aiProvider');
  if (provider === 'openrouter') {
    return settings.get('openrouterModel').trim();
  }
  if (provider === 'gemini') {
    const override = (settings.get('geminiModel') || '').trim();
    return isPlausibleModelId(override) ? override : DEFAULT_GEMINI_MODEL;
  }
  const override = (settings.get('aiModelOverride') || '').trim();
  return isPlausibleModelId(override) ? override : DEFAULT_MODEL;
}

/** Error tail for every AI feature: immediate toast + a durable,
 *  coalescing chip entry. The payload is unbounded provider text the
 *  user often needs to re-read or copy (rate limits, auth, model
 *  errors) — exactly what a cursor tooltip loses. */
export function aiFailureNotice(tool: string, err: unknown): void {
  const msg = err instanceof Error ? err.message : String(err);
  postNotice({
    severity: 'error',
    title: `${tool} failed`,
    body: `${tool}: ${msg}`,
    key: `ai:${tool}`,
  });
}

export const AI_DISABLED_MESSAGE = 'AI features are disabled — enable them in Settings.';
export const AI_NO_KEY_MESSAGE = 'Set an API key in Settings to use AI features.';

/** One shared entry gate for every AI feature: toasts the blocking
 *  reason and returns false when AI can't run (master switch off, or
 *  no key for the active provider). The toast audit found this guard
 *  hand-copied at 17 call sites — copy edits now happen here once. */
export function aiGateToast(route?: LlmRoute): boolean {
  if (roundModeBlocksAi(route)) {
    showToast(ROUND_MODE_AI_MESSAGE);
    return false;
  }
  if (!settings.get('aiFeaturesEnabled')) {
    showToast(AI_DISABLED_MESSAGE);
    return false;
  }
  // A locally-routed feature needs no cloud key at all.
  if (usesLocalModel(route)) return true;
  if (!activeApiKey()) {
    showToast(AI_NO_KEY_MESSAGE);
    return false;
  }
  return true;
}

/** Whether calls on this route go to the local model rather than the
 *  selected provider. Only the cite route can, only when its setting is
 *  on, and only on a desktop build that has the model (the web app and
 *  Lite don't; there the setting is hidden and the route stays cloud). */
export function usesLocalModel(route: LlmRoute | undefined): boolean {
  return (
    route === 'cite' &&
    settings.get('aiLocalCites') &&
    getElectronHost()?.citeModelAvailable() === true
  );
}

/** The API key for the currently selected provider, trimmed. Single
 *  source so every AI feature reads the right key when the provider
 *  changes. */
export function activeApiKey(): string {
  const provider = settings.get('aiProvider');
  const key =
    provider === 'openrouter'
      ? settings.get('openrouterApiKey')
      : provider === 'gemini'
        ? settings.get('geminiApiKey')
        : settings.get('anthropicApiKey');
  return key.trim();
}

/** Whether AI features are usable right now: master switch on AND the
 *  active provider has a key. (An OpenRouter key with no model still
 *  reads as configured; the missing model surfaces as a friendly error
 *  on use, mirroring how a retired Claude id already behaves.) */
export function aiConfigured(): boolean {
  return settings.get('aiFeaturesEnabled') && activeApiKey() !== '';
}

/** Custom error so callers can branch on AI-specific failures
 *  (missing key, auth error, rate limit, retired model, safety refusal,
 *  generic network) without parsing string messages. */
export class LlmError extends Error {
  constructor(
    message: string,
    /** HTTP status when the call reached the server, else `null`. */
    public readonly status: number | null,
    public readonly kind:
      | 'no-key'
      | 'auth'
      | 'rate-limit'
      | 'server'
      | 'network'
      | 'parse'
      | 'model'
      | 'refusal'
      | 'round-mode',
  ) {
    super(message);
    this.name = 'LlmError';
  }
}

/** Hard ceiling on any single provider request. Generous — big
 *  generations (tables from images, long repairs) legitimately run for
 *  minutes — but a hung connection no longer spins the AI activity
 *  indicator forever. */
const REQUEST_TIMEOUT_MS = 300_000;

/** Both providers document 429/5xx as retry-with-backoff (Anthropic adds
 *  529 "overloaded"; OpenRouter adds 408/502/503 pass-throughs). One
 *  automatic retry absorbs the transient blips; anything persistent still
 *  surfaces after the second attempt. Returns the delay before the retry,
 *  or null when the status isn't transient — or the server asked for a
 *  longer wait than an interactive action should silently absorb.
 *  Exported for tests. */
export function transientRetryDelayMs(status: number, retryAfter: string | null): number | null {
  if (status === 429) {
    const s = Number(retryAfter);
    if (Number.isFinite(s) && s > 0) return s <= 8 ? s * 1000 : null;
    return 2000;
  }
  if (status === 408 || status >= 500) return 1500;
  return null;
}

/** Test seam: the retry pause. Tests stub `wait` so retries don't
 *  slow the suite down. */
export const llmSleep = {
  wait: (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms)),
};

/** `fetch` with the request timeout and uniform network-failure wrapping.
 *  Timeouts and connection failures both become `'network'`-kind errors —
 *  the caller can't tell them apart in any actionable way. */
async function fetchWithTimeout(
  url: string,
  init: RequestInit,
  providerName: string,
): Promise<Response> {
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(), REQUEST_TIMEOUT_MS);
  try {
    const res = await fetch(url, { ...init, signal: ctl.signal });
    // Read the BODY under the same timer: `fetch` resolves on headers, and a
    // connection that stalls mid-body would otherwise never time out — the
    // spinner ran until TCP gave up and Repair kept its edit lease (audit
    // item 22). Hand back a Response holding the buffered body so the
    // callers' `res.json()` / `res.status` / headers work unchanged.
    let text: string;
    try {
      text = await res.text();
    } catch (e) {
      // Only a timeout is ours to report; any other body problem (already
      // consumed, not readable) goes back to the caller's own handling.
      if ((e as { name?: string } | null)?.name === 'AbortError') throw e;
      return res;
    }
    const bodiless = res.status === 204 || res.status === 205 || res.status === 304;
    return new Response(bodiless ? null : text, {
      status: res.status,
      statusText: res.statusText,
      headers: res.headers,
    });
  } catch (e) {
    // Shape-check rather than instanceof: DOMException doesn't inherit
    // Error in every runtime (same lesson as `isFileGoneError`).
    if ((e as { name?: string } | null)?.name === 'AbortError') {
      throw new LlmError(
        `The request to ${providerName} timed out after ${Math.round(REQUEST_TIMEOUT_MS / 60_000)} minutes — try again.`,
        null,
        'network',
      );
    }
    throw new LlmError(
      `Network error contacting ${providerName}: ${e instanceof Error ? e.message : String(e)}`,
      null,
      'network',
    );
  } finally {
    clearTimeout(timer);
  }
}

type OpenRouterBlock =
  | { type: 'text'; text: string }
  | { type: 'image_url'; image_url: { url: string } };

interface OpenRouterMessage {
  role: string;
  content: string | OpenRouterBlock[];
}

function toOpenRouterContent(content: string | LlmContentBlock[]): string | OpenRouterBlock[] {
  if (typeof content === 'string') return content;
  return content.map((b): OpenRouterBlock =>
    b.type === 'text'
      ? { type: 'text', text: b.text }
      : {
          type: 'image_url',
          image_url: { url: `data:${b.source.media_type};base64,${b.source.data}` },
        },
  );
}

/** Translate an Anthropic-shaped request's system + messages into the
 *  OpenRouter (OpenAI-chat) message array: the top-level `system` field
 *  becomes a leading `system` message, image blocks become `image_url`
 *  data URLs. Exported for testing. */
export function toOpenRouterMessages(req: LlmRequest): OpenRouterMessage[] {
  const msgs: OpenRouterMessage[] = [];
  if (req.system) msgs.push({ role: 'system', content: req.system });
  for (const m of req.messages) {
    msgs.push({ role: m.role, content: toOpenRouterContent(m.content) });
  }
  return msgs;
}

/** Parse an OpenRouter chat-completions response into `LlmReply`.
 *  Maps `finish_reason: 'length'` to `'max_tokens'` so callers' truncation
 *  checks (`stopReason === 'max_tokens'`) keep working. OpenRouter can also
 *  deliver failures INSIDE an HTTP 200 — a top-level `error` envelope, a
 *  choice whose `finish_reason` is `'error'` (the upstream provider died
 *  mid-generation), or `'content_filter'` (moderation cut the output) —
 *  all of which must surface as errors, not as a truncated "answer".
 *  Exported for testing. */
export function parseOpenRouterReply(json: unknown, who = 'OpenRouter'): LlmReply {
  const topError = (json as { error?: { message?: string } })?.error;
  if (typeof topError?.message === 'string' && topError.message) {
    throw new LlmError(`${who} reported an error: ${topError.message}`, null, 'server');
  }
  const choice = (
    json as {
      choices?: Array<{
        message?: { content?: string };
        finish_reason?: string;
        error?: { message?: string };
      }>;
    }
  )?.choices?.[0];
  const text = choice?.message?.content ?? '';
  const fr = choice?.finish_reason;
  if (fr === 'error') {
    const why = choice?.error?.message;
    throw new LlmError(
      `The model provider failed while generating the reply${why ? ` (${why})` : ''} — try again.`,
      null,
      'server',
    );
  }
  if (fr === 'content_filter') {
    throw new LlmError(
      "The reply was cut off by the model provider's content filter. This can misfire on " +
        'sensitive research topics — try rephrasing, trimming the selection, or a different model.',
      null,
      'refusal',
    );
  }
  if (!text) {
    // A reasoning model can spend the entire token budget on hidden
    // thinking and return empty content with finish_reason: 'length'.
    // Point the user at the fix rather than a bare "empty response".
    if (fr === 'length') {
      throw new LlmError(
        'The model used its whole token budget on reasoning and returned no text. ' +
          'Raise "Max output tokens" under Settings -> Comments & AI (reasoning ' +
          'models need a higher value), or pick a non-reasoning model.',
        null,
        'parse',
      );
    }
    throw new LlmError(`${who} returned an empty response.`, null, 'parse');
  }
  const stopReason = fr === 'length' ? 'max_tokens' : fr;
  return { text, stopReason };
}

/** Sampling parameters the newest Claude models reject with a 400 whose
 *  message names the parameter. Used both to auto-strip `temperature` and
 *  to keep such 400s out of the retired-model heuristic (their messages
 *  often contain the word "model" too). */
const SAMPLING_PARAM = /\btemperature\b|\btop_p\b|\btop_k\b/i;

function throwAnthropicHttpError(
  status: number,
  errType: string,
  detail: string,
  requestedModel: string,
): never {
  // A retired / unknown model id comes back as a 404 not_found_error, or
  // a 4xx whose message names the model. Surface a friendly, actionable
  // message instead of the raw API text. Sampling-parameter rejections
  // also mention "model" — those are not model errors.
  const looksLikeModelError =
    !SAMPLING_PARAM.test(detail) &&
    (errType === 'not_found_error' ||
      status === 404 ||
      (status >= 400 && status < 500 && /\bmodel\b/i.test(detail)));
  if (looksLikeModelError) {
    throw new LlmError(
      `The AI model "${requestedModel}" was rejected by Anthropic — it may have been retired. ` +
        `Update CardMirror to the latest version, or, if you'd rather not update the whole app, ` +
        `set a newer model under Settings → Comments & AI → AI model.`,
      status,
      'model',
    );
  }
  if (status === 529 || errType === 'overloaded_error') {
    throw new LlmError(
      'Anthropic is temporarily overloaded — wait a moment and try again.',
      status,
      'server',
    );
  }
  if (status === 403) {
    throw new LlmError(
      `Anthropic rejected the request as not permitted for this API key (403)${detail ? `: ${detail}` : ''}`,
      status,
      'auth',
    );
  }
  const kind: LlmError['kind'] = status === 401 ? 'auth' : status === 429 ? 'rate-limit' : 'server';
  throw new LlmError(`Anthropic API returned ${status}${detail ? `: ${detail}` : ''}`, status, kind);
}

/** Read a server-sent-events body, calling `onData` with each event's
 *  `data:` payload (JSON-parsed; `[DONE]` and unparseable payloads skipped). */
async function readSse(res: Response, providerName: string, onData: (data: unknown) => void): Promise<void> {
  const reader = res.body?.getReader();
  if (!reader) throw new LlmError(`${providerName} sent no response body.`, res.status, 'parse');
  const decoder = new TextDecoder();
  let buf = '';
  const flush = (block: string): void => {
    const data = block
      .split('\n')
      .filter((l) => l.startsWith('data:'))
      .map((l) => l.slice(5).replace(/^ /, ''))
      .join('\n');
    if (!data || data === '[DONE]') return;
    let parsed: unknown;
    try {
      parsed = JSON.parse(data);
    } catch {
      return;
    }
    onData(parsed);
  };
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      buf += decoder.decode(value, { stream: true }).replace(/\r\n?/g, '\n');
      let at = buf.indexOf('\n\n');
      while (at >= 0) {
        flush(buf.slice(0, at));
        buf = buf.slice(at + 2);
        at = buf.indexOf('\n\n');
      }
    }
  } catch (e) {
    if (e instanceof LlmError) throw e;
    throw new LlmError(
      `The connection to ${providerName} dropped mid-reply: ${e instanceof Error ? e.message : String(e)}`,
      null,
      'network',
    );
  }
  if (buf.trim()) flush(buf);
}

/** A streamed Anthropic reply, folded back into the non-streaming shape. */
async function readAnthropicStream(res: Response, onText: (t: string) => void): Promise<unknown> {
  let text = '';
  let stopReason: string | undefined;
  await readSse(res, 'Anthropic', (d) => {
    const ev = d as {
      type?: string;
      delta?: { type?: string; text?: string; stop_reason?: string };
      error?: { message?: string };
    };
    if (ev.type === 'content_block_delta' && ev.delta?.type === 'text_delta') {
      text += ev.delta.text ?? '';
      onText(text);
    } else if (ev.type === 'message_delta' && ev.delta?.stop_reason) {
      stopReason = ev.delta.stop_reason;
    } else if (ev.type === 'error') {
      throw new LlmError(`Anthropic stopped mid-reply: ${ev.error?.message ?? 'unknown error'}`, null, 'server');
    }
  });
  return { content: [{ type: 'text', text }], stop_reason: stopReason };
}

/** A streamed OpenRouter reply, folded back into the non-streaming shape. */
async function readOpenRouterStream(res: Response, onText: (t: string) => void): Promise<unknown> {
  let text = '';
  let finish: string | undefined;
  let error: unknown;
  await readSse(res, 'OpenRouter', (d) => {
    const ev = d as {
      choices?: Array<{ delta?: { content?: string }; finish_reason?: string | null }>;
      error?: unknown;
    };
    if (ev.error) error = ev.error;
    const c = ev.choices?.[0];
    if (c?.delta?.content) {
      text += c.delta.content;
      onText(text);
    }
    if (c?.finish_reason) finish = c.finish_reason;
  });
  if (error && !text) return { error };
  return { choices: [{ message: { content: text }, finish_reason: finish }] };
}

/** A streamed Gemini reply, folded back into the non-streaming shape. */
async function readGeminiStream(res: Response, onText: (t: string) => void): Promise<unknown> {
  let text = '';
  let finishReason: string | undefined;
  let promptFeedback: unknown;
  await readSse(res, 'Gemini', (d) => {
    const ev = d as {
      candidates?: Array<{ content?: { parts?: Array<{ text?: string; thought?: boolean }> }; finishReason?: string }>;
      promptFeedback?: unknown;
    };
    if (ev.promptFeedback) promptFeedback = ev.promptFeedback;
    const c = ev.candidates?.[0];
    const piece = (c?.content?.parts ?? [])
      .filter((p) => !p.thought)
      .map((p) => p.text ?? '')
      .join('');
    if (piece) {
      text += piece;
      onText(text);
    }
    if (c?.finishReason) finishReason = c.finishReason;
  });
  return {
    ...(promptFeedback ? { promptFeedback } : {}),
    candidates: [{ content: { parts: [{ text }] }, finishReason }],
  };
}

async function callAnthropicApi(req: LlmRequest): Promise<LlmReply> {
  const requestedModel = req.model ?? resolveAiModel();
  let temperature = req.temperature;
  let transientRetries = 1;
  for (;;) {
    const body = {
      model: requestedModel,
      max_tokens: req.maxTokens ?? defaultMaxTokens(),
      ...(temperature != null ? { temperature } : {}),
      ...(req.system ? { system: req.system } : {}),
      messages: req.messages,
      ...(req.onText ? { stream: true } : {}),
    };

    const res = await fetchWithTimeout(
      ANTHROPIC_MESSAGES_URL,
      {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          'x-api-key': req.apiKey,
          'anthropic-version': ANTHROPIC_VERSION,
          // Required for direct-browser calls. Confirms the user opted
          // in to client-side API key exposure (we set it knowingly).
          'anthropic-dangerous-direct-browser-access': 'true',
        },
        body: JSON.stringify(body),
      },
      'Anthropic',
    );

    if (!res.ok) {
      let detail = '';
      let errType = '';
      try {
        const payload = (await res.json()) as { error?: { message?: string; type?: string } };
        detail = payload?.error?.message ?? '';
        errType = payload?.error?.type ?? '';
      } catch {
        // Body wasn't JSON. Fall back to status text.
      }
      // The newest Claude models reject sampling parameters outright
      // (400 naming `temperature`). Retry once without it rather than
      // failing an otherwise-valid request — the low-temperature ask was
      // best-effort determinism, never a guarantee.
      if (res.status === 400 && temperature != null && SAMPLING_PARAM.test(detail)) {
        temperature = undefined;
        continue;
      }
      const delay =
        transientRetries > 0
          ? transientRetryDelayMs(res.status, res.headers.get('retry-after'))
          : null;
      if (delay !== null) {
        transientRetries--;
        await llmSleep.wait(delay);
        continue;
      }
      throwAnthropicHttpError(res.status, errType, detail, requestedModel);
    }

    let json: unknown;
    try {
      json = req.onText ? await readAnthropicStream(res, req.onText) : await res.json();
    } catch (e) {
      if (e instanceof LlmError) throw e;
      throw new LlmError(
        `Failed to parse Anthropic response: ${e instanceof Error ? e.message : String(e)}`,
        res.status,
        'parse',
      );
    }

    // Safety classifiers decline with a SUCCESSFUL response carrying
    // `stop_reason: 'refusal'` (content empty, or a partial that must not
    // be passed off as an answer). Check before the empty-text fallback so
    // the user sees why, not "empty response".
    const stopReason = (json as { stop_reason?: string })?.stop_reason;
    if (stopReason === 'refusal') {
      throw new LlmError(
        'Claude declined this request (safety filters). These can misfire on sensitive ' +
          'research topics — try rephrasing, or trimming the selection to just what the task needs.',
        res.status,
        'refusal',
      );
    }

    // Response shape:
    //   { id, type: 'message', role: 'assistant',
    //     content: [{ type: 'text', text: '...' }, ...], ... }
    // We concatenate all text-typed content blocks; tool/structured
    // blocks (none expected for chat) are ignored.
    const content = (json as { content?: Array<{ type?: string; text?: string }> })?.content ?? [];
    const text = content
      .filter((c) => c.type === 'text')
      .map((c) => c.text ?? '')
      .join('');
    if (!text) {
      throw new LlmError('Anthropic returned an empty response.', res.status, 'parse');
    }
    return { text, stopReason };
  }
}

function throwOpenRouterHttpError(
  status: number,
  detail: string,
  reasons: string[],
  providerName: string,
  model: string,
): never {
  // 402: out of credits — the one OpenRouter failure the user can fix on
  // their account page, so name the fix instead of echoing the envelope.
  if (status === 402) {
    throw new LlmError(
      `Your OpenRouter account is out of credits (402)${detail ? `: ${detail}` : ''}. ` +
        `Add credits at openrouter.ai and try again.`,
      status,
      'server',
    );
  }
  // 403: the upstream provider's moderation flagged the INPUT. The
  // envelope's metadata says who flagged it and why.
  if (status === 403) {
    const who = providerName ? `${providerName}'s moderation` : "the model provider's moderation";
    const why = reasons.length ? ` Flagged for: ${reasons.join(', ')}.` : '';
    throw new LlmError(
      `The request was declined by ${who}.${why} This can misfire on sensitive research ` +
        `topics — try rephrasing, trimming the selection, or a different model.`,
      status,
      'refusal',
    );
  }
  const looksLikeModelError =
    !SAMPLING_PARAM.test(detail) &&
    (status === 404 || (status >= 400 && status < 500 && /\bmodel\b/i.test(detail)));
  if (looksLikeModelError) {
    throw new LlmError(
      `The AI model "${model}" was rejected by OpenRouter - check the model id under ` +
        `Settings -> Comments & AI -> OpenRouter model.`,
      status,
      'model',
    );
  }
  const kind: LlmError['kind'] = status === 401 ? 'auth' : status === 429 ? 'rate-limit' : 'server';
  throw new LlmError(`OpenRouter API returned ${status}${detail ? `: ${detail}` : ''}`, status, kind);
}

async function callOpenRouter(req: LlmRequest): Promise<LlmReply> {
  const model = req.model ?? resolveAiModel();
  if (!model) {
    throw new LlmError(
      'No OpenRouter model is set - add one under Settings -> Comments & AI -> ' +
        'OpenRouter model (e.g. anthropic/claude-sonnet-4.6).',
      null,
      'model',
    );
  }
  let temperature = req.temperature;
  let transientRetries = 1;
  for (;;) {
    const body = {
      model,
      max_tokens: req.maxTokens ?? defaultMaxTokens(),
      ...(temperature != null ? { temperature } : {}),
      messages: toOpenRouterMessages(req),
      ...(req.onText ? { stream: true } : {}),
    };

    const res = await fetchWithTimeout(
      OPENROUTER_CHAT_URL,
      {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          authorization: `Bearer ${req.apiKey}`,
        },
        body: JSON.stringify(body),
      },
      'OpenRouter',
    );

    if (!res.ok) {
      let detail = '';
      let reasons: string[] = [];
      let providerName = '';
      try {
        const payload = (await res.json()) as {
          error?: {
            message?: string;
            metadata?: { reasons?: string[]; provider_name?: string };
          };
        };
        detail = payload?.error?.message ?? '';
        reasons = payload?.error?.metadata?.reasons ?? [];
        providerName = payload?.error?.metadata?.provider_name ?? '';
      } catch {
        // Body wasn't JSON. Fall back to status.
      }
      // Sampling-param rejection passed through from the upstream model
      // (the newest Claude models reject `temperature`): retry without it.
      if (res.status === 400 && temperature != null && SAMPLING_PARAM.test(detail)) {
        temperature = undefined;
        continue;
      }
      const delay =
        transientRetries > 0
          ? transientRetryDelayMs(res.status, res.headers.get('retry-after'))
          : null;
      if (delay !== null) {
        transientRetries--;
        await llmSleep.wait(delay);
        continue;
      }
      throwOpenRouterHttpError(res.status, detail, reasons, providerName, model);
    }

    let json: unknown;
    try {
      json = req.onText ? await readOpenRouterStream(res, req.onText) : await res.json();
    } catch (e) {
      if (e instanceof LlmError) throw e;
      throw new LlmError(
        `Failed to parse OpenRouter response: ${e instanceof Error ? e.message : String(e)}`,
        res.status,
        'parse',
      );
    }
    return parseOpenRouterReply(json);
  }
}

type GeminiPart =
  | { text: string }
  | { inlineData: { mimeType: string; data: string } };

interface GeminiContent {
  role: 'user' | 'model';
  parts: GeminiPart[];
}

function toGeminiParts(content: string | LlmContentBlock[]): GeminiPart[] {
  if (typeof content === 'string') return [{ text: content }];
  return content.map((b): GeminiPart =>
    b.type === 'text'
      ? { text: b.text }
      : { inlineData: { mimeType: b.source.media_type, data: b.source.data } },
  );
}

/** Translate an Anthropic-shaped request's messages into Gemini's
 *  `contents` array — Gemini names the assistant turn `'model'`, not
 *  `'assistant'`. Exported for testing. */
export function toGeminiContents(req: LlmRequest): GeminiContent[] {
  return req.messages.map((m) => ({
    role: m.role === 'assistant' ? 'model' : 'user',
    parts: toGeminiParts(m.content),
  }));
}

/** Parse a Gemini `generateContent` response into `LlmReply`. Maps
 *  `finishReason: 'MAX_TOKENS'` to `stopReason: 'max_tokens'` so callers'
 *  truncation checks keep working. A prompt-level block
 *  (`promptFeedback.blockReason`) or a safety/recitation finish reason
 *  both surface as `'refusal'`-kind errors rather than an empty answer.
 *  Exported for testing. */
export function parseGeminiReply(json: unknown): LlmReply {
  const blockReason = (json as { promptFeedback?: { blockReason?: string } })?.promptFeedback
    ?.blockReason;
  if (blockReason) {
    throw new LlmError(
      `Gemini declined this request (${blockReason}). These can misfire on sensitive ` +
        'research topics — try rephrasing, or trimming the selection to just what the task needs.',
      null,
      'refusal',
    );
  }
  const candidate = (
    json as {
      candidates?: Array<{
        content?: { parts?: Array<{ text?: string }> };
        finishReason?: string;
      }>;
    }
  )?.candidates?.[0];
  const finishReason = candidate?.finishReason;
  if (finishReason === 'SAFETY' || finishReason === 'RECITATION' || finishReason === 'PROHIBITED_CONTENT') {
    throw new LlmError(
      'Gemini declined this request (safety filters). These can misfire on sensitive ' +
        'research topics — try rephrasing, or trimming the selection to just what the task needs.',
      null,
      'refusal',
    );
  }
  const text = (candidate?.content?.parts ?? []).map((p) => p.text ?? '').join('');
  if (!text) {
    if (finishReason === 'MAX_TOKENS') {
      throw new LlmError(
        'The model used its whole token budget on reasoning and returned no text. ' +
          'Raise "Max output tokens" under Settings -> Comments & AI (reasoning ' +
          'models need a higher value), or pick a different model.',
        null,
        'parse',
      );
    }
    throw new LlmError('Gemini returned an empty response.', null, 'parse');
  }
  const stopReason = finishReason === 'MAX_TOKENS' ? 'max_tokens' : finishReason;
  return { text, stopReason };
}

function throwGeminiHttpError(
  status: number,
  errStatus: string,
  detail: string,
  requestedModel: string,
): never {
  if (status === 400 && /api key/i.test(detail)) {
    throw new LlmError(`Gemini rejected the request: invalid API key.`, status, 'auth');
  }
  const looksLikeModelError =
    !SAMPLING_PARAM.test(detail) &&
    (status === 404 ||
      errStatus === 'NOT_FOUND' ||
      (status >= 400 && status < 500 && /\bmodel\b/i.test(detail)));
  if (looksLikeModelError) {
    throw new LlmError(
      `The AI model "${requestedModel}" was rejected by Gemini — it may not exist or may have ` +
        `been retired. Set a valid model id under Settings → Comments & AI → Gemini model.`,
      status,
      'model',
    );
  }
  if (status === 429 || errStatus === 'RESOURCE_EXHAUSTED') {
    throw new LlmError(
      'Gemini rate-limited this request — wait a moment and try again.',
      status,
      'rate-limit',
    );
  }
  if (status === 401 || status === 403 || errStatus === 'PERMISSION_DENIED' || errStatus === 'UNAUTHENTICATED') {
    throw new LlmError(
      `Gemini rejected the request as not permitted for this API key${detail ? `: ${detail}` : ''}`,
      status,
      'auth',
    );
  }
  if (status === 503 || errStatus === 'UNAVAILABLE') {
    throw new LlmError(
      'Gemini is temporarily unavailable — wait a moment and try again.',
      status,
      'server',
    );
  }
  const kind: LlmError['kind'] = status === 429 ? 'rate-limit' : 'server';
  throw new LlmError(`Gemini API returned ${status}${detail ? `: ${detail}` : ''}`, status, kind);
}

async function callGeminiApi(req: LlmRequest): Promise<LlmReply> {
  const requestedModel = req.model ?? resolveAiModel();
  let temperature = req.temperature;
  let transientRetries = 1;
  for (;;) {
    const body: Record<string, unknown> = {
      contents: toGeminiContents(req),
      generationConfig: {
        maxOutputTokens: req.maxTokens ?? defaultMaxTokens(),
        ...(temperature != null ? { temperature } : {}),
      },
    };
    if (req.system) body.systemInstruction = { parts: [{ text: req.system }] };

    const res = await fetchWithTimeout(
      req.onText
        ? `${GEMINI_GENERATE_URL}${encodeURIComponent(requestedModel)}:streamGenerateContent?alt=sse`
        : `${GEMINI_GENERATE_URL}${encodeURIComponent(requestedModel)}:generateContent`,
      {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          // Header form (rather than the `?key=` query param) so the key
          // never lands in request URLs — history, proxy logs, etc.
          'x-goog-api-key': req.apiKey,
        },
        body: JSON.stringify(body),
      },
      'Gemini',
    );

    if (!res.ok) {
      let detail = '';
      let errStatus = '';
      try {
        const payload = (await res.json()) as { error?: { message?: string; status?: string } };
        detail = payload?.error?.message ?? '';
        errStatus = payload?.error?.status ?? '';
      } catch {
        // Body wasn't JSON. Fall back to status.
      }
      if (res.status === 400 && temperature != null && SAMPLING_PARAM.test(detail)) {
        temperature = undefined;
        continue;
      }
      const delay =
        transientRetries > 0
          ? transientRetryDelayMs(res.status, res.headers.get('retry-after'))
          : null;
      if (delay !== null) {
        transientRetries--;
        await llmSleep.wait(delay);
        continue;
      }
      throwGeminiHttpError(res.status, errStatus, detail, requestedModel);
    }

    let json: unknown;
    try {
      json = req.onText ? await readGeminiStream(res, req.onText) : await res.json();
    } catch (e) {
      if (e instanceof LlmError) throw e;
      throw new LlmError(
        `Failed to parse Gemini response: ${e instanceof Error ? e.message : String(e)}`,
        res.status,
        'parse',
      );
    }
    return parseGeminiReply(json);
  }
}

/** The local model emits its reasoning inline as a leading
 *  `<think>…</think>` block. It is never part of the answer. Exported
 *  for testing. */
export function stripThinkBlock(text: string): string {
  return text.replace(/^\s*<think>[\s\S]*?<\/think>\s*/i, '');
}

/** Starts the model's reply with an already-closed reasoning block, so
 *  it answers directly — the form its cite training used. */
export const NO_THINK_PREFILL = '<think>\n\n</think>\n\n';

const LOCAL_SETTINGS_HINT = 'Settings -> Comments & AI -> Local cite model';

/** The `unloadLocalCiteModel` command: stop the model server now and
 *  say what happened. It starts again on the next cite. */
export async function unloadLocalCiteModel(): Promise<void> {
  const host = getElectronHost();
  if (!host?.citeModelAvailable()) {
    showToast('The local cite model is only available in the desktop app.');
    return;
  }
  const wasLoaded = await host.citeModelUnload();
  showToast(
    wasLoaded
      ? 'Local cite model unloaded. It will load again the next time you format a cite.'
      : "The local cite model isn't loaded.",
  );
}

/** One request to the downloadable local model. The main process owns
 *  the model files and the server (see apps/desktop/src/cite-model);
 *  this only builds the body and turns its failures into the same
 *  `LlmError`s the cloud providers raise. */
async function callLocal(req: LlmRequest): Promise<LlmReply> {
  const host = getElectronHost();
  if (!host?.citeModelAvailable()) {
    throw new LlmError('The local cite model is only available in the desktop app.', null, 'network');
  }
  const body = JSON.stringify({
    max_tokens: req.maxTokens ?? defaultMaxTokens(),
    temperature: req.temperature ?? 0,
    messages: [...toOpenRouterMessages(req), { role: 'assistant', content: NO_THINK_PREFILL }],
  });
  const r = await host.citeModelChat({ body, timeoutMs: REQUEST_TIMEOUT_MS });
  if (!r.ok) {
    if (r.error === 'not-installed') {
      throw new LlmError(
        `The local cite model isn't downloaded yet - download it under ${LOCAL_SETTINGS_HINT}, ` +
          `or turn off "Use a local model for cites".`,
        null,
        'model',
      );
    }
    if (r.error === 'start-failed') {
      throw new LlmError(`The local cite model couldn't start. ${r.message}`.trim(), null, 'server');
    }
    if (r.error === 'timeout') {
      throw new LlmError('The local cite model took too long to answer - try again.', null, 'network');
    }
    throw new LlmError(
      `The local cite model stopped answering - try again.${r.message ? ` (${r.message})` : ''}`,
      null,
      'network',
    );
  }
  let json: unknown = null;
  try {
    json = JSON.parse(r.body);
  } catch {
    // Handled below: a non-JSON body is an error either way.
  }
  if (r.status < 200 || r.status >= 300) {
    const err = (json as { error?: { message?: string } | string } | null)?.error;
    const detail = typeof err === 'string' ? err : (err?.message ?? '');
    throw new LlmError(
      `The local cite model returned ${r.status}${detail ? `: ${detail}` : ''}`,
      r.status,
      'server',
    );
  }
  if (json === null) {
    throw new LlmError('The local cite model returned an unreadable reply.', r.status, 'parse');
  }
  const reply = parseOpenRouterReply(json, 'The local cite model');
  const text = stripThinkBlock(reply.text);
  if (!text.trim()) {
    throw new LlmError('The local cite model returned an empty reply.', null, 'parse');
  }
  return { ...reply, text };
}

export async function callLlm(req: LlmRequest): Promise<LlmReply> {
  // The one place every AI request passes through, so the Round Mode
  // block cannot be stepped around by a caller that skips its own gate.
  if (roundModeBlocksAi(req.route)) throw new LlmError(ROUND_MODE_AI_MESSAGE, null, 'round-mode');
  if (usesLocalModel(req.route)) return callLocal(req);
  if (!req.apiKey || !req.apiKey.trim()) {
    throw new LlmError('API key is not set - open Settings to add one.', null, 'no-key');
  }
  const provider = settings.get('aiProvider');
  if (provider === 'openrouter') return callOpenRouter(req);
  if (provider === 'gemini') return callGeminiApi(req);
  return callAnthropicApi(req);
}
