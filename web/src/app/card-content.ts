import { prepareImage } from "../components/card/image-loading"
import {
  type CardRouteInput,
  catalogOf,
  faceBasics,
  type ImageIndex,
  type JsonObject,
  loadFaceCandidates,
  loadImagePage,
  type LocatedCard,
  locateRegionalPrintings,
  type Row,
  sharedAnnotatedTextResolver,
  type SnapshotClient,
  stringValue,
} from "../data"

export interface CardContent extends LocatedCard {
  readonly client: SnapshotClient
  readonly images: ImageIndex
}

export function pinCardClient(
  client: SnapshotClient,
  snapshot: LocatedCard["snapshot"],
  cardId: string,
): SnapshotClient {
  const hash = snapshot.manifestHash
  return {
    ...client,
    snapshot: () => snapshot,
    fragments: (key, signal, requestedHash) => {
      if (requestedHash !== undefined && requestedHash !== hash)
        return Promise.reject(new DOMException("snapshot replaced", "AbortError"))
      return client.fragments(
        key,
        signal,
        hash,
        snapshot.cardOnly ? { id: cardId, bootstrap: snapshot.bootstrap } : undefined,
      )
    },
  }
}

/** Resolve basic text before the page commit; preloads yield between preparation steps. */
export async function prepareCardContent(
  client: SnapshotClient,
  located: LocatedCard,
  language: string,
  preloadSignal?: AbortSignal,
  routeSignal?: AbortSignal,
): Promise<CardContent> {
  if (preloadSignal) await yieldCardPreload(preloadSignal)
  const { printing } = located
  const initial = located.snapshot
  const scoped = pinCardClient(client, initial, printing.cardId)
  const [withCandidates, editions] = await Promise.all([
    loadFaceCandidates(scoped, initial, printing.cardId, printing.region),
    initial.cardOnly
      ? locateRegionalPrintings(
          scoped,
          initial,
          printing.cardId,
          printing.region,
          routeSignal ?? preloadSignal ?? new AbortController().signal,
          "all",
        )
      : undefined,
  ])
  const present = new Set(withCandidates.bootstrap.map((part) => part.identity))
  const snapshot = editions
    ? {
        ...withCandidates,
        bootstrap: [
          ...withCandidates.bootstrap,
          ...editions.parts.filter((part) => !present.has(part.identity)),
        ],
      }
    : withCandidates
  const pinned = initial.cardOnly ? pinCardClient(client, snapshot, printing.cardId) : scoped
  routeSignal?.throwIfAborted()
  if (preloadSignal) await yieldCardPreload(preloadSignal)
  const catalog = catalogOf(snapshot)
  if (preloadSignal) await yieldCardPreload(preloadSignal)
  // Candidate metadata extends the catalog; the resolver loads this card's text closure itself.
  const resolver = sharedAnnotatedTextResolver(pinned, printing.cardId)
  if (preloadSignal) await yieldCardPreload(preloadSignal)
  const pointers = new Map<string, JsonObject>()
  const add = (owner: JsonObject, field: string) => {
    const pointer = { owner, field, ordinal: null }
    pointers.set(JSON.stringify(pointer), pointer)
  }
  const faces = catalog.index.facesOf(printing.cardId).map((face) => {
    const faceId = stringValue(face["id"])
    const revision = catalog.index.displayRevision(faceId, printing.region)
    const wording = catalog.index.wording(faceId, printing.region)
    const candidates = (wording?.["candidates"] ?? []) as Row[]
    const own = candidates.filter((candidate) => candidate["printing_id"] === printing.id)
    const nameId = faceBasics(catalog.index, faceId, printing.region, printing.id).revision?.["id"]
    if (typeof nameId === "string") add({ kind: "face_revision", id: nameId }, "name")
    const effects = new Set<string>()
    if (revision) effects.add(stringValue(revision["id"]))
    const candidateRevisions = new Set(candidates.map((candidate) => candidate["revision_id"]))
    const visible = revision
      ? own
      : candidates.filter(
          (candidate) => candidate["printing_id"] === printing.id || candidateRevisions.size === 1,
        )
    for (const candidate of visible) {
      if (typeof candidate["revision_id"] === "string") effects.add(candidate["revision_id"])
    }
    for (const id of effects) add({ kind: "face_revision", id }, "effect")
    const owner = { kind: "printing_face", id: printing.id, face_id: faceId }
    for (const field of ["name", "effect", "flavor"]) add(owner, field)
    return { printingId: printing.id, faceId }
  })
  const [images] = await Promise.all([
    loadImagePage(pinned, faces, routeSignal).catch((error: unknown): ImageIndex => {
      if (initial.cardOnly) throw error
      return {
        cardImage: () => undefined,
        asset: () => undefined,
        known: () => true,
        failed: true,
      }
    }),
    // A text that cannot load shows its own error after the commit; the card itself was located.
    Promise.all(
      [...pointers.values()].map(async (pointer) => {
        const resolve = (requested: JsonObject) =>
          resolver.resolve(requested, language).catch((error: unknown) => {
            if (initial.cardOnly) throw error
            return null
          })
        const value = await resolve(pointer)
        await Promise.all(
          (value?.originalSections ?? []).map(({ ordinal }) =>
            resolve({ owner: pointer["owner"] ?? null, field: "section", ordinal }),
          ),
        )
      }),
    ),
  ])
  const prepareFace = ({ printingId, faceId }: { printingId: string; faceId: string }) => {
    const source = images.cardImage(printingId, faceId)
    return source ? prepareImage(source, preloadSignal) : Promise.resolve()
  }
  if (preloadSignal) {
    for (const face of faces) await prepareFace(face)
  } else await Promise.all(faces.map(prepareFace))
  routeSignal?.throwIfAborted()
  preloadSignal?.throwIfAborted()
  return { ...located, snapshot: pinned.snapshot() ?? initial, catalog, client: pinned, images }
}

export function cardContentKey(
  client: SnapshotClient,
  input: CardRouteInput,
  language: string,
  attempt: number,
): string {
  return JSON.stringify([
    client.base,
    client.snapshot()?.manifestHash,
    input.edition,
    language,
    attempt,
    input.namespace,
    input.key,
    input.hint
      ? [
          input.hint.id,
          input.hint.cardId,
          input.hint.cardOwner,
          input.hint.printingOwner,
          input.hint.region,
        ]
      : null,
  ])
}

/** Cached fragments still need a task boundary so input can cancel the next expensive step. */
export async function yieldCardPreload(preloadSignal: AbortSignal): Promise<void> {
  await new Promise<void>((resolve) => {
    setTimeout(resolve, 0)
  })
  preloadSignal.throwIfAborted()
}
