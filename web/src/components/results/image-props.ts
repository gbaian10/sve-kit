import type { ImageIndex, ImageSource } from "../../data"

export function sameImageSource(before: ImageSource | undefined, after: ImageSource | undefined) {
  return (
    before?.src === after?.src && before?.width === after?.width && before?.height === after?.height
  )
}

/** The large CardImage slot only reads these values from the shared index. */
export function sameCardImage(
  before: ImageIndex | undefined,
  after: ImageIndex | undefined,
  printingId: string,
  faceId: string,
) {
  if (before === after) return true
  if (!before || !after) return false
  const beforeAsset = before.asset(printingId, faceId)
  const afterAsset = after.asset(printingId, faceId)
  return (
    sameImageSource(before.cardImage(printingId, faceId), after.cardImage(printingId, faceId)) &&
    (beforeAsset === undefined) === (afterAsset === undefined) &&
    beforeAsset?.["availability"] === afterAsset?.["availability"] &&
    beforeAsset?.["publication_state"] === afterAsset?.["publication_state"] &&
    (before.known?.(printingId, faceId) === false) ===
      (after.known?.(printingId, faceId) === false) &&
    Boolean(before.eager?.(printingId, faceId)) === Boolean(after.eager?.(printingId, faceId)) &&
    before.priority?.(printingId, faceId) === after.priority?.(printingId, faceId) &&
    Boolean(before.failedFace?.(printingId, faceId) ?? before.failed) ===
      Boolean(after.failedFace?.(printingId, faceId) ?? after.failed)
  )
}
