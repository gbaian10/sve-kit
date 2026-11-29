type Value = string | number | null

interface Statement {
  bind(...values: Value[]): Statement

  first<Row>(): Promise<Row | null>
  // eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- D1 supplies the selected row shape.
  all<Row>(): Promise<{ results: Row[] }>
  run(): Promise<unknown>
}

export interface AccountDb {
  prepare(query: string): Statement
  // eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- D1 supplies the selected row shape.
  batch<Row = unknown>(statements: Statement[]): Promise<{ results: Row[] }[]>
}

export function accountDb(binding: unknown): AccountDb | null {
  if (typeof binding !== "object" || binding === null) return null
  const db = binding as Partial<AccountDb>
  return typeof db.prepare === "function" && typeof db.batch === "function"
    ? (db as AccountDb)
    : null
}

export interface Session {
  id: string
  hash: string
}

export const activeSession = `EXISTS (
  SELECT 1 FROM account_sessions WHERE account_id = ? AND token_hash = ? AND expires_at > ?
)`

export function sessionArgs(session: Session): [string, string, number] {
  return [session.id, session.hash, Date.now()]
}
