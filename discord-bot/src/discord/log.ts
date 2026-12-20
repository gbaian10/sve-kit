import { NOTFOUND } from "node:dns"
import { getSystemErrorMap } from "node:util"

import { DiscordAPIError, DiscordjsErrorCodes } from "discord.js"

// What the adapter writes to its log, and how it times the stages of an event.

function write(event: string, fields: Record<string, string | number | undefined>): void {
  console.log(JSON.stringify({ time: new Date().toISOString(), event, ...fields }))
}

// One line per event: what happened, where, how long. Never message text or the token.
export function log(event: string, fields: Record<string, number> = {}): void {
  write(event, fields)
}

/** The stage each error came out of: the innermost one a stopwatch was timing when it was thrown. */
const STAGES = new WeakMap<object, Stage>()

type Stage = "defer" | "draw" | "price" | "image" | "edit" | "reply" | "update"

function errorClass(error: unknown): string {
  if (error instanceof DiscordAPIError) return "DiscordAPIError"
  for (const type of [TypeError, RangeError, SyntaxError, URIError, ReferenceError])
    if (error instanceof type) return type.name
  return error instanceof Error ? "Error" : typeof error
}

function errorFields(error: unknown): Record<string, string | number | undefined> {
  // Discord errors retain the request, and even a stack can contain lines from the payload.
  const failure = error instanceof Error ? error : undefined
  const discord = error instanceof DiscordAPIError ? error : undefined
  return {
    error: errorClass(error),
    code: typeof discord?.code === "number" ? discord.code : undefined,
    status: discord?.status,
    cause: failure?.cause === undefined ? undefined : errorClass(failure.cause),
    stage: failure && STAGES.get(failure),
  }
}

export function report(event: string, error: unknown): void {
  write(event, errorFields(error))
}

/** The steps of starting up, for the line that says one of them failed. */
export type StartStep = "settings" | "register" | "data" | "connect"

const START_CODES = new Set<string>([
  ...Array.from(getSystemErrorMap().values(), ([name]) => name),
  NOTFOUND,
  "ERR_PARSE_ARGS_UNKNOWN_OPTION",
  "ERR_PARSE_ARGS_INVALID_OPTION_VALUE",
  ...Object.values(DiscordjsErrorCodes),
])

/**
 * The code of an error or of what caused it, when it is one of the fixed words Node and
 * discord.js use (`ENOENT`, `TokenInvalid`). Anything else in that place is not repeated.
 */
function fixedCode(error: unknown): string | undefined {
  for (let at = error, depth = 0; at instanceof Error && depth < 4; at = at.cause, depth++) {
    const code = (at as { code?: unknown }).code
    if (typeof code === "string" && START_CODES.has(code)) return code
  }
  return undefined
}

/**
 * A start that failed. Nobody has written anything to the bot yet, and a start that cannot say
 * why it failed cannot be put right, so this line says more than `report` does: the step, and
 * the code of a file, network or login error. `reason` is for a sentence written in this
 * repository, as a settings error is: it names a setting and never repeats its value.
 */
export function reportStart(event: string, error: unknown, step: StartStep, reason?: string): void {
  const fields = errorFields(error)
  write(event, { ...fields, code: fields["code"] ?? fixedCode(error), step, reason })
}

/**
 * Where the time of one event went: milliseconds by stage (`<stage>_ms`) and sizes, for the line
 * that reports it. Only numbers, so nothing a reader should not see can end up in the log.
 */
export interface Stopwatch {
  readonly spans: Record<string, number>
  add(name: string, value: number): void
  time<T>(stage: Stage, work: () => Promise<T>): Promise<T>
}
export function stopwatch(): Stopwatch {
  const spans: Record<string, number> = {}
  const add = (name: string, value: number) => {
    spans[name] = (spans[name] ?? 0) + value
  }
  return {
    spans,
    add,
    async time(stage, work) {
      const from = performance.now()
      try {
        return await work()
      } catch (error) {
        // The innermost stage is the one that failed: the stages around it only pass it on.
        if (error instanceof Error && !STAGES.has(error)) STAGES.set(error, stage)
        throw error
      } finally {
        add(`${stage}_ms`, Math.round(performance.now() - from))
      }
    },
  }
}
/** A file to upload with a message, already read. */
export interface Upload {
  readonly attachment: Buffer
  readonly name: string
}
