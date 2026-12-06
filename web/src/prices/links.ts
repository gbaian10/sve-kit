import type { Offer, Shop } from "./data"

const HTTPS_URL = /^https:\/\/([^/?#]+)(\/[^?#]*)?(?:\?([^#]*))?$/i
const INVALID_URL_CHARACTER = /[\s\\#]|\p{Cc}/u
const ITEM_SLOT = "{item_id}"
const SEARCH_SLOT = "{card_no}"

function httpsUrl(raw: string): URL | undefined {
  const authority = HTTPS_URL.exec(raw)?.[1]
  if (authority === undefined || authority.includes("@") || INVALID_URL_CHARACTER.test(raw))
    return undefined
  try {
    const url = new URL(raw)
    if (url.protocol === "https:" && url.username === "" && url.password === "" && url.hash === "")
      return url
  } catch {
    return undefined
  }
}

function templateUrl(
  template: string,
  slot: typeof ITEM_SLOT | typeof SEARCH_SLOT,
  value: string,
  origin: string,
): string | undefined {
  if (value === "" || INVALID_URL_CHARACTER.test(template)) return undefined
  const parts = template.split(slot)
  if (parts.length !== 2 || /[{}]/.test(parts.join(""))) return undefined
  try {
    const url = httpsUrl(parts.join(encodeURIComponent(value)))
    if (url?.origin !== origin) return undefined
    if (slot === ITEM_SLOT && !url.pathname.split("/").includes(value)) return undefined
    return url.href
  } catch {
    return undefined
  }
}

export function shopLink(offer: Offer, shop: Shop, cardNo: string): string | undefined {
  return itemLink(offer.item_id, shop, cardNo)
}

/** A shop's product page for an item id, else its search for the card number. */
export function itemLink(
  item: string | null | undefined,
  shop: Shop,
  cardNo: string,
): string | undefined {
  const home = httpsUrl(shop.home_url)
  if (home === undefined) return undefined

  const product = shop.product_url_template
  const productPath = product === null ? undefined : HTTPS_URL.exec(product)?.[2]
  if (
    item &&
    /^[0-9]+$/.test(item) &&
    product !== null &&
    productPath?.split("/").includes(ITEM_SLOT)
  ) {
    const href = templateUrl(product, ITEM_SLOT, item, home.origin)
    if (href !== undefined) return href
  }

  const search = shop.search_url_template
  const query = search === null ? undefined : HTTPS_URL.exec(search)?.[3]
  if (
    search === null ||
    !query?.split("&").some((param) => {
      const equal = param.indexOf("=")
      return equal !== -1 && param.slice(equal + 1) === SEARCH_SLOT
    })
  )
    return undefined
  return templateUrl(search, SEARCH_SLOT, cardNo, home.origin)
}
