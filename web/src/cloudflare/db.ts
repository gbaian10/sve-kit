type Value = string | number | null

interface Statement {
  bind(...values: Value[]): Statement

  first<Row>(): Promise<Row | null>
  // eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- D1 supplies the selected row shape.
  all<Row>(): Promise<{ results: Row[] }>
  run(): Promise<unknown>
}

export interface D1Database {
  prepare(query: string): Statement
  // eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- D1 supplies the selected row shape.
  batch<Row = unknown>(statements: Statement[]): Promise<{ results: Row[] }[]>
}

export function d1Database(binding: unknown): D1Database | null {
  if (typeof binding !== "object" || binding === null) return null
  const db = binding as Partial<D1Database>
  return typeof db.prepare === "function" && typeof db.batch === "function"
    ? (db as D1Database)
    : null
}
