/** One object store in a database of its own; `label` names it in errors. */
export function objectStore(
  database: string,
  store: string,
  label: string,
  parameters?: IDBObjectStoreParameters,
) {
  let connection: Promise<IDBDatabase> | undefined

  function open(): Promise<IDBDatabase> {
    connection ??= new Promise<IDBDatabase>((resolve, reject) => {
      const request = indexedDB.open(database, 1)
      request.onupgradeneeded = () => {
        request.result.createObjectStore(store, parameters)
      }
      request.onsuccess = () => {
        const opened = request.result
        // Another tab upgrading or deleting the database needs this connection gone.
        opened.onversionchange = () => {
          opened.close()
          connection = undefined
        }
        resolve(opened)
      }
      request.onerror = () => {
        reject(request.error ?? new Error(`Cannot open the ${label} database`))
      }
      request.onblocked = () => {
        reject(new Error(`The ${label} database is blocked by another tab`))
      }
    }).catch((error: unknown) => {
      connection = undefined
      throw error
    })
    return connection
  }

  async function transact<T>(
    mode: IDBTransactionMode,
    work: (objects: IDBObjectStore) => IDBRequest<T>,
  ): Promise<T> {
    const opened = await open()
    return new Promise<T>((resolve, reject) => {
      const transaction = opened.transaction(store, mode)
      const request = work(transaction.objectStore(store))
      // A write counts only once the transaction commits, not when the request succeeds.
      transaction.oncomplete = () => {
        resolve(request.result)
      }
      transaction.onerror = transaction.onabort = () => {
        reject(transaction.error ?? new Error(`The ${label} database transaction failed`))
      }
    })
  }

  return { open, transact }
}
